// 平台判定：移动端（Android / iOS）与桌面端使用不同的布局与能力集。
// 后端 app_info 返回的 platform 是权威来源；首屏信息未返回前用 UA 兜底，避免闪一下桌面布局。
export function isMobilePlatform(platform?: string): boolean {
  if (platform === "android" || platform === "ios") return true;
  if (platform) return false;
  return (
    typeof navigator !== "undefined" &&
    /Android|iPhone|iPad|iPod/i.test(navigator.userAgent)
  );
}
