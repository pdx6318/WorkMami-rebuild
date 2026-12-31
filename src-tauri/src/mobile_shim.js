// 移动端注入脚本：应用内打开 WorkBuddy 授权页时做两件事
// 1) 伪装桌面 UA / Client Hints / 触摸点：登录页是同一份 SPA，由脚本按 UA 决定布局；
//    桌面模式才会渲染「微信扫码登录」二维码 + 手机号/SSO/QQ/邮箱等登录方式，
//    移动模式只有「微信登录」按钮（会尝试唤起微信小程序，WebView 里跳不过去）。
// 2) 注入悬浮「返回应用」按钮：应用内登录页没有原生导航栏/返回键，靠它回到应用。
(function () {
  try {
    if (window.__WM_MOBILE_SHIM__) return;
    window.__WM_MOBILE_SHIM__ = true;

    var origin = String(location.protocol + "//" + location.host).toLowerCase();
    var isApp =
      location.protocol === "tauri:" ||
      location.protocol === "file:" ||
      origin.indexOf("localhost") >= 0;
    // 应用自身的本地页面保持原始 UA（前端有 UA 兜底判平台，改了会误判）
    if (isApp) return;

    var DESKTOP_UA =
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

    try {
      Object.defineProperty(navigator, "userAgent", {
        get: function () {
          return DESKTOP_UA;
        },
        configurable: true,
      });
    } catch (e) {}
    try {
      Object.defineProperty(navigator, "appVersion", {
        get: function () {
          return DESKTOP_UA.replace("Mozilla/", "");
        },
        configurable: true,
      });
    } catch (e) {}
    try {
      Object.defineProperty(navigator, "platform", {
        get: function () {
          return "Win32";
        },
        configurable: true,
      });
    } catch (e) {}
    try {
      Object.defineProperty(navigator, "maxTouchPoints", {
        get: function () {
          return 0;
        },
        configurable: true,
      });
    } catch (e) {}
    try {
      var fakeUAData = {
        mobile: false,
        platform: "Windows",
        brands: [
          { brand: "Chromium", version: "126" },
          { brand: "Google Chrome", version: "126" },
        ],
        getHighEntropyValues: function () {
          return Promise.resolve({
            mobile: false,
            platform: "Windows",
            platformVersion: "10.0.0",
            architecture: "x86",
            model: "",
            uaFullVersion: "126.0.0.0",
          });
        },
        toJSON: function () {
          return { mobile: false, platform: "Windows", brands: this.brands };
        },
      };
      Object.defineProperty(navigator, "userAgentData", {
        get: function () {
          return fakeUAData;
        },
        configurable: true,
      });
    } catch (e) {}

    // 触发原生退出：Rust 插件的 on_navigation 拦截该地址并导航回应用。
    // 不能直接跳应用地址（iOS 禁止页面脚本跳 tauri://），也不能调应用命令
    // （Tauri 的 ACL 会拦截远程授权页发起的 IPC）。
    var EXIT_URL = "https://wm-exit.invalid/__wm_exit__";

    function mountBack() {
      if (!document.body) return;
      if (document.getElementById("wm-mobile-back")) return;
      var b = document.createElement("button");
      b.id = "wm-mobile-back";
      b.type = "button";
      b.textContent = "← 返回应用";
      b.setAttribute("aria-label", "返回应用");
      var s = b.style;
      s.position = "fixed";
      s.right = "14px";
      s.bottom = "calc(22px + env(safe-area-inset-bottom, 0px))";
      s.zIndex = "2147483647";
      s.padding = "10px 16px";
      s.borderRadius = "22px";
      s.border = "1px solid rgba(255,255,255,0.18)";
      s.background = "rgba(24,24,28,0.9)";
      s.color = "#fff";
      s.fontSize = "14px";
      s.fontWeight = "600";
      s.lineHeight = "1.2";
      s.boxShadow = "0 6px 20px rgba(0,0,0,0.35)";
      s.webkitTapHighlightColor = "transparent";
      s.cursor = "pointer";
      var leaving = false;
      function leaveLogin() {
        if (leaving) return;
        leaving = true;
        try { b.textContent = "正在返回…"; } catch (e) {}
        try {
          location.href = EXIT_URL;
        } catch (e) {}
        // 若原生拦截未生效，恢复按钮以便重试
        setTimeout(function () {
          leaving = false;
          try { b.textContent = "← 返回应用"; } catch (e) {}
        }, 1500);
      }
      b.addEventListener(
        "click",
        function (ev) {
          ev.preventDefault();
          ev.stopPropagation();
          leaveLogin();
        },
        true,
      );
      b.addEventListener(
        "touchstart",
        function (ev) {
          ev.stopPropagation();
        },
        true,
      );
      document.body.appendChild(b);
    }

    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", mountBack, false);
    } else {
      mountBack();
    }
    // 授权页是 SPA，登录过程中可能重渲染 DOM；轮询一段时间兜底，避免按钮消失
    var n = 0;
    var timer = setInterval(function () {
      n++;
      mountBack();
      if (n > 120) clearInterval(timer);
    }, 500);
  } catch (e) {}
})();
