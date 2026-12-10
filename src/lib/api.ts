import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Status = "stopped" | "starting" | "running" | "error";

export interface ModelEntry {
  id: string;
  model_name: string;
  litellm_model: string;
  env_var: string;
  rpm: number;
  enabled: boolean;
}
export interface Fallback { from: string; to: string[] }
export interface RouterConfig {
  port: number;
  litellm_path: string;
  models: ModelEntry[];
  routing_strategy: string;
  num_retries: number;
  allowed_fails: number;
  cooldown_time: number;
  enable_pre_call_checks: boolean;
  fallbacks: Fallback[];
}
export interface ConfigView {
  config: RouterConfig;
  has_key: Record<string, boolean>;
  status: Status;
}
export interface ModelCheck {
  id: string;
  model: string;
  valid: boolean | null;
  message: string;
}
export interface ModelVerification {
  models: ModelCheck[];
  recommended_model: string | null;
}
export interface Observation {
  event: "attempt" | "success" | "failure";
  model: string;
  status?: number | null;
  kind?: string;
  quota?: Record<string, string>;
}

export const getConfig = () => invoke<ConfigView>("get_config");
export const saveConfig = (config: RouterConfig) => invoke<void>("save_config", { config });
export const verifyModels = (config: RouterConfig) => invoke<ModelVerification>("verify_models", { config });
export const setApiKey = (envVar: string, value: string) => invoke<boolean>("set_api_key", { envVar, value });
export const deleteApiKey = (envVar: string) => invoke<boolean>("delete_api_key", { envVar });
export const startProxy = () => invoke<void>("start_proxy");
export const stopProxy = () => invoke<void>("stop_proxy");
export const checkHealth = () => invoke<boolean>("check_health");
export const onLog = (cb: (l: string) => void) => listen<string>("proxy-log", (e) => cb(e.payload));
export const onStatus = (cb: (s: Status) => void) => listen<Status>("proxy-status", (e) => cb(e.payload));
export const onObservation = (cb: (o: Observation) => void) => listen<Observation>("proxy-observation", (e) => cb(e.payload));
