import json

from litellm.integrations.custom_logger import CustomLogger


def emit(event, model, **fields):
    print("[keycycle-event] " + json.dumps(
        {"event": event, "model": model, **fields}, ensure_ascii=True
    ), flush=True)


def quota_headers(headers):
    result = {}
    if headers is None:
        return result
    for key, value in headers.items():
        name = str(key).lower().removeprefix("llm_provider-")
        if (name.startswith("x-ratelimit-") or name == "retry-after") and len(name) <= 80:
            text = str(value)
            if len(text) <= 80 and all(c.isalnum() or c in ".:- " for c in text):
                result[name] = text
    return result


def failure_quota(response):
    result = quota_headers(getattr(response, "headers", None))
    if response is None:
        return result
    try:
        body = response.json()
    except ValueError:
        return result
    if not isinstance(body, dict) or not isinstance(body.get("error"), dict):
        return result
    details = body["error"].get("details", [])
    if not isinstance(details, list):
        return result
    for detail in details:
        if not isinstance(detail, dict):
            continue
        if detail.get("@type") == "type.googleapis.com/google.rpc.QuotaFailure":
            violations = detail.get("violations", [])
            if isinstance(violations, list):
                for violation in violations:
                    if not isinstance(violation, dict):
                        continue
                    metric, value = violation.get("quotaMetric"), violation.get("quotaValue")
                    if isinstance(metric, str) and isinstance(value, (str, int)):
                        metric, value = metric[:160], str(value)
                        if value.isdigit() and all(c.isalnum() or c in "./_-" for c in metric):
                            result[f"limite {metric}"] = value
        if detail.get("@type") == "type.googleapis.com/google.rpc.RetryInfo":
            delay = detail.get("retryDelay")
            if isinstance(delay, str) and len(delay) <= 30 and all(c.isdigit() or c in ".s" for c in delay):
                result["délai avant nouvel essai"] = delay
    return result


def model_name(data):
    model = data.get("model")
    if not isinstance(model, str):
        return ""
    provider = data.get("custom_llm_provider")
    if isinstance(provider, str) and provider and not model.startswith(provider + "/"):
        return provider + "/" + model
    return model


def error_kind(exception):
    status = getattr(exception, "status_code", None)
    if "reasoning_content" in str(exception) and status == 400:
        return "reasoning"
    if status == 429:
        return "quota"
    if status in (401, 403):
        return "credentials"
    if status == 400:
        return "request"
    if isinstance(status, int) and status >= 500:
        return "provider"
    name = type(exception).__name__.lower()
    if "timeout" in name:
        return "timeout"
    if "connection" in name:
        return "connection"
    return "unknown"


class Observer(CustomLogger):
    async def async_pre_call_deployment_hook(self, kwargs, call_type):
        emit("attempt", model_name(kwargs))

    async def async_post_call_success_deployment_hook(self, request_data, response, call_type):
        hidden = getattr(response, "_hidden_params", {}) or {}
        headers = hidden.get("additional_headers") or getattr(response, "_response_headers", None)
        emit("success", model_name(request_data), quota=quota_headers(headers))

    async def async_post_call_streaming_deployment_hook(self, request_data, response_chunk, call_type):
        if not request_data.get("_keycycle_stream_observed"):
            request_data["_keycycle_stream_observed"] = True
            emit("success", model_name(request_data), quota=quota_headers(request_data.get("response_headers")))

    async def async_post_call_failure_deployment_hook(
        self, request_data, exception, call_type, fallback_depth=None
    ):
        response = getattr(exception, "response", None)
        status = getattr(exception, "status_code", None)
        emit("failure", model_name(request_data),
             status=status if isinstance(status, int) else None,
             kind=error_kind(exception),
             quota=failure_quota(response))


observer = Observer()
