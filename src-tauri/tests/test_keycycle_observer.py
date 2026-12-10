import contextlib
import io
import json
import sys
import unittest
from pathlib import Path

import httpx
import litellm
from openai import AsyncOpenAI

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
from keycycle_observer import Observer, error_kind, failure_quota, quota_headers


class ObserverTests(unittest.IsolatedAsyncioTestCase):
    async def test_real_litellm_completion_emits_model_and_provider_headers(self):
        async def handler(request):
            return httpx.Response(
                200,
                headers={"x-ratelimit-remaining-tokens": "42"},
                json={
                    "id": "test", "object": "chat.completion", "created": 1,
                    "model": "test-model",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
                },
            )

        old_callbacks = litellm.callbacks
        litellm.callbacks = [Observer()]
        output = io.StringIO()
        try:
            async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
                openai_client = AsyncOpenAI(api_key="test", base_url="https://example.test", http_client=client)
                with contextlib.redirect_stdout(output):
                    await litellm.acompletion(
                        model="openai/test-model", api_key="test", api_base="https://example.test",
                        messages=[{"role": "user", "content": "hi"}], client=openai_client,
                    )
        finally:
            litellm.callbacks = old_callbacks
        events = [
            json.loads(line.split(" ", 1)[1])
            for line in output.getvalue().splitlines()
            if line.startswith("[keycycle-event] ")
        ]
        self.assertTrue(any(event["event"] == "attempt" and event["model"] == "openai/test-model" for event in events), events)
        successes = [event for event in events if event["event"] == "success"]
        self.assertEqual(successes[-1]["quota"]["x-ratelimit-remaining-tokens"], "42")

    async def test_streaming_reports_provider_quota(self):
        async def handler(request):
            return httpx.Response(
                200, headers={"x-ratelimit-remaining-requests": "8", "content-type": "text/event-stream"},
                text='data: {"id":"test","object":"chat.completion.chunk","created":1,"model":"test-model","choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":null}]}\n\ndata: {"id":"test","object":"chat.completion.chunk","created":1,"model":"test-model","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n',
            )

        old_callbacks = litellm.callbacks
        litellm.callbacks = [Observer()]
        output = io.StringIO()
        try:
            async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
                openai_client = AsyncOpenAI(api_key="test", base_url="https://example.test", http_client=client)
                with contextlib.redirect_stdout(output):
                    stream = await litellm.acompletion(
                        model="openai/test-model", api_key="test", api_base="https://example.test",
                        messages=[{"role": "user", "content": "hi"}], client=openai_client, stream=True,
                    )
                    async for _ in stream:
                        pass
        finally:
            litellm.callbacks = old_callbacks
        events = [
            json.loads(line.split(" ", 1)[1])
            for line in output.getvalue().splitlines()
            if line.startswith("[keycycle-event] ")
        ]
        successes = [event for event in events if event["event"] == "success"]
        self.assertEqual(successes[-1]["model"], "openai/test-model")
        self.assertEqual(successes[-1]["quota"]["x-ratelimit-remaining-requests"], "8")

    async def test_rate_limit_failure_is_reported(self):
        async def handler(request):
            return httpx.Response(
                429, headers={"retry-after": "5", "x-ratelimit-remaining-tokens": "0"},
                json={"error": {"message": "rate limit", "type": "rate_limit_error"}},
            )

        old_callbacks = litellm.callbacks
        litellm.callbacks = [Observer()]
        output = io.StringIO()
        try:
            async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
                openai_client = AsyncOpenAI(api_key="test", base_url="https://example.test", http_client=client, max_retries=0)
                with contextlib.redirect_stdout(output), self.assertRaises(litellm.RateLimitError):
                    await litellm.acompletion(
                        model="openai/test-model", api_key="test", api_base="https://example.test",
                        messages=[{"role": "user", "content": "hi"}], client=openai_client, num_retries=0,
                    )
        finally:
            litellm.callbacks = old_callbacks
        events = [
            json.loads(line.split(" ", 1)[1])
            for line in output.getvalue().splitlines()
            if line.startswith("[keycycle-event] ")
        ]
        failures = [event for event in events if event["event"] == "failure"]
        self.assertEqual(failures[-1]["model"], "openai/test-model")
        self.assertEqual(failures[-1]["kind"], "quota")
        self.assertEqual(failures[-1]["quota"]["retry-after"], "5")

    async def test_router_reports_fallback_attempt(self):
        requests = []

        async def handler(request):
            payload = json.loads(request.content)
            requests.append(payload["model"])
            if payload["model"] == "primary":
                return httpx.Response(429, json={"error": {"message": "rate limit"}})
            return httpx.Response(200, json={
                "id": "test", "object": "chat.completion", "created": 1, "model": "backup",
                "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
            })

        old_callbacks = litellm.callbacks
        litellm.callbacks = [Observer()]
        output = io.StringIO()
        try:
            async with httpx.AsyncClient(transport=httpx.MockTransport(handler)) as client:
                openai_client = AsyncOpenAI(api_key="test", base_url="https://example.test", http_client=client, max_retries=0)
                router = litellm.Router(
                    model_list=[
                        {"model_name": "primary", "litellm_params": {"model": "openai/primary", "api_key": "test"}},
                        {"model_name": "backup", "litellm_params": {"model": "openai/backup", "api_key": "test"}},
                    ],
                    fallbacks=[{"primary": ["backup"]}], num_retries=0,
                )
                with contextlib.redirect_stdout(output):
                    await router.acompletion(
                        model="primary", messages=[{"role": "user", "content": "hi"}], client=openai_client,
                    )
        finally:
            litellm.callbacks = old_callbacks
        events = [
            json.loads(line.split(" ", 1)[1])
            for line in output.getvalue().splitlines()
            if line.startswith("[keycycle-event] ")
        ]
        self.assertEqual(requests, ["primary", "backup"])
        self.assertTrue(any(event["event"] == "failure" and event["model"] == "openai/primary" for event in events), events)
        self.assertTrue(any(event["event"] == "success" and event["model"] == "openai/backup" for event in events), events)

    def test_quota_filter_and_error_categories(self):
        self.assertEqual(
            quota_headers({"llm_provider-x-ratelimit-remaining-tokens": "100", "authorization": "secret"}),
            {"x-ratelimit-remaining-tokens": "100"},
        )
        error = Exception("unsupported reasoning_content")
        error.status_code = 400
        self.assertEqual(error_kind(error), "reasoning")
        error.status_code = 429
        self.assertEqual(error_kind(error), "quota")
        response = httpx.Response(429, json={"error": {"details": [
            {"@type": "type.googleapis.com/google.rpc.QuotaFailure", "violations": [
                {"quotaMetric": "generativelanguage.googleapis.com/generate_content_free_tier_input_token_count", "quotaValue": "250000"}
            ]},
            {"@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "4s"},
        ]}})
        self.assertEqual(failure_quota(response), {
            "limite generativelanguage.googleapis.com/generate_content_free_tier_input_token_count": "250000",
            "délai avant nouvel essai": "4s",
        })


if __name__ == "__main__":
    unittest.main()
