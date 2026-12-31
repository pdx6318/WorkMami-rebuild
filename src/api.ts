// 统一封装 Tauri invoke，集中类型与错误处理。
import { invoke } from "@tauri-apps/api/core";
import type {
  Account,
  AppInfo,
  AppSettings,
  CheckinResult,
  CheckinStatus,
  CreditLedger,
  ModelInfo,
  OAuthPoll,
  OAuthStart,
  RefreshResult,
  TravelOverview,
} from "./types";

export const api = {
  // 通用 / 系统
  appInfo: () => invoke<AppInfo>("app_info"),
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<void>("save_settings", { settings }),

  // 账号
  listAccounts: () => invoke<Account[]>("list_accounts"),
  credentialStatus: (uid: string) =>
    invoke<boolean>("credential_status", { uid }),
  setAccountEnabled: (uid: string, enabled: boolean) =>
    invoke<void>("set_account_enabled", { uid, enabled }),
  setAccountTags: (uid: string, tags: string[]) =>
    invoke<void>("set_account_tags", { uid, tags }),
  deleteAccount: (uid: string) => invoke<void>("delete_account", { uid }),
  refreshQuota: (uids?: string[]) =>
    invoke<RefreshResult[]>("refresh_quota", { uids: uids ?? null }),
  creditLedger: (uid: string, days: number) =>
    invoke<CreditLedger>("credit_ledger", { uid, days }),

  // WorkBuddy 内置模型列表（实时）
  listModels: (uid?: string) =>
    invoke<ModelInfo[]>("list_models", { uid: uid ?? null }),

  // OAuth
  oauthBegin: () => invoke<OAuthStart>("oauth_begin"),
  oauthPoll: (sessionId: string) =>
    invoke<OAuthPoll>("oauth_poll", { sessionId }),

  // 签到
  checkinStatus: (uid: string) =>
    invoke<CheckinStatus>("checkin_status", { uid }),
  checkinAll: () => invoke<CheckinResult[]>("checkin_all"),
  checkinOne: (uid: string) => invoke<CheckinResult>("checkin_one", { uid }),

  // 猫猫旅行
  travelOverview: () => invoke<TravelOverview>("travel_overview"),
  travelDepart: (uid: string, locationId: number) =>
    invoke<unknown>("travel_depart", { uid, locationId }),
  travelClaim: (uid: string) => invoke<unknown>("travel_claim", { uid }),

};

// 错误信息规整：后端 WmError 序列化为 {code, message}，也可能是字符串。
export function errText(e: unknown): string {
  if (e == null) return "未知错误";
  if (typeof e === "string") return e;
  const obj = e as Record<string, unknown>;
  if (typeof obj.message === "string") return obj.message;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}
