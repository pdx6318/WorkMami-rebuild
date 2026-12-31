import { useEffect, useMemo, useState } from "react";
import { ConfigProvider, Layout, Segmented, theme as antdTheme } from "antd";
import type { ThemeConfig } from "antd";
import zhCN from "antd/locale/zh_CN";
import {
  CompassOutlined,
  GiftOutlined,
  TeamOutlined,
} from "@ant-design/icons";
import { useStore } from "./store";
import { isMobilePlatform } from "./platform";
import logo from "./assets/logo.png";
import Accounts from "./pages/Accounts";
import Checkin from "./pages/Checkin";
import Travel from "./pages/Travel";

const { Content, Header } = Layout;

const MENU = [
  { key: "accounts", label: "账号管理", icon: <TeamOutlined /> },
  { key: "checkin", label: "签到中心", icon: <GiftOutlined /> },
  { key: "travel", label: "猫猫旅行", icon: <CompassOutlined /> },
];

function useSystemDark() {
  const [sysDark, setSysDark] = useState(
    () => window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true,
  );
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = (e: MediaQueryListEvent) => setSysDark(e.matches);
    mq.addEventListener?.("change", handler);
    return () => mq.removeEventListener?.("change", handler);
  }, []);
  return sysDark;
}

export default function App() {
  const [active, setActive] = useState("accounts");
  const init = useStore((s) => s.init);
  const themePref = useStore((s) => s.settings.theme);
  const setThemePref = useStore((s) => s.setThemePref);
  const platform = useStore((s) => s.info?.platform);
  const sysDark = useSystemDark();

  // 移动端平台强制使用紧凑头部；桌面窗口被缩窄时也回退。
  const mobilePlatform = isMobilePlatform(platform);
  const [narrow, setNarrow] = useState(
    () => typeof window !== "undefined" && window.innerWidth < 900,
  );
  useEffect(() => {
    const onResize = () => setNarrow(window.innerWidth < 900);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  const compact = mobilePlatform || narrow;

  useEffect(() => {
    void init();
  }, [init]);

  const isDark = themePref === "dark" || (themePref === "system" && sysDark);

  const theme = useMemo<ThemeConfig>(
    () => ({
      token: { colorPrimary: "#7c3aed", borderRadius: 8 },
      algorithm: isDark ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
    }),
    [isDark],
  );

  const pages = (
    <>
      {active === "accounts" && <Accounts />}
      {active === "checkin" && <Checkin />}
      {active === "travel" && <Travel />}
    </>
  );

  return (
    <ConfigProvider locale={zhCN} theme={theme}>
      <Layout style={{ height: "100vh" }}>
        <Header
          style={{
            background: isDark ? "#141414" : "#fff",
            paddingTop: "env(safe-area-inset-top)",
            paddingLeft: 14,
            paddingRight: 10,
            display: "flex",
            alignItems: "center",
            gap: 10,
            height: "calc(54px + env(safe-area-inset-top))",
            lineHeight: "normal",
            borderBottom: `1px solid ${isDark ? "#303030" : "#f0f0f0"}`,
            flexShrink: 0,
          }}
        >
          <img
            src={logo}
            alt="WorkMami"
            style={{
              width: 32,
              height: 32,
              borderRadius: 8,
              display: "block",
              boxShadow: "0 2px 10px rgba(0,0,0,0.35)",
            }}
          />
          <span
            style={{
              fontSize: 19,
              fontWeight: 800,
              letterSpacing: 3,
              background:
                "linear-gradient(95deg,#6d28d9 0%,#8b5cf6 50%,#c084fc 100%)",
              WebkitBackgroundClip: "text",
              backgroundClip: "text",
              color: "transparent",
              whiteSpace: "nowrap",
            }}
          >
            WorkMami
          </span>
          <span style={{ flex: 1 }} />
          <Segmented
            size="small"
            value={themePref}
            onChange={(v) => setThemePref(v as string)}
            options={
              compact
                ? [
                    { label: "自动", value: "system" },
                    { label: "暗", value: "dark" },
                    { label: "亮", value: "light" },
                  ]
                : [
                    { label: "跟随系统", value: "system" },
                    { label: "暗色", value: "dark" },
                    { label: "亮色", value: "light" },
                  ]
            }
          />
        </Header>
        <Content
          style={{
            background: isDark ? "#000" : "#f5f5f5",
            flex: 1,
            minHeight: 0,
            overflow: "hidden",
          }}
        >
          {pages}
        </Content>
        <div
          style={{
            flexShrink: 0,
            background: isDark ? "#141414" : "#fff",
            borderTop: `1px solid ${isDark ? "#303030" : "#f0f0f0"}`,
            paddingBottom: "env(safe-area-inset-bottom)",
          }}
        >
          <nav className="wm-bottom-nav">
            {MENU.map((m) => {
              const on = active === m.key;
              return (
                <button
                  key={m.key}
                  type="button"
                  className={`wm-nav-btn${on ? " active" : ""}`}
                  onClick={() => setActive(m.key)}
                >
                  <span className="wm-nav-icon">{m.icon}</span>
                  <span>{m.label}</span>
                </button>
              );
            })}
          </nav>
          <div
            style={{
              textAlign: "center",
              fontSize: 10,
              lineHeight: "18px",
              paddingBottom: 4,
              color: isDark ? "#6a6a6a" : "#999",
            }}
          >
            VX：sdqd6318 · 基于 WorkMami 开源项目改版 · 仅供个人学习研究
          </div>
        </div>
      </Layout>
    </ConfigProvider>
  );
}
