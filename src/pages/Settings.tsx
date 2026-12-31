import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Divider,
  Modal,
  Space,
  Switch,
  Tag,
  Typography,
  message,
} from "antd";
import {
  DesktopOutlined,
  FolderOpenOutlined,
  ReloadOutlined,
  SettingOutlined,
} from "@ant-design/icons";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errText } from "../api";
import { isMobilePlatform } from "../platform";
import { useStore } from "../store";
import type { StorageInfo } from "../types";

const { Paragraph, Text } = Typography;

function fmtBytes(n: number): string {
  if (!n) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${units[i]}`;
}

export default function Settings() {
  const info = useStore((s) => s.info);
  const settings = useStore((s) => s.settings);
  const setMinimizeToTray = useStore((s) => s.setMinimizeToTray);
  const mobile = isMobilePlatform(info?.platform);

  const [storage, setStorage] = useState<StorageInfo>();
  const [autostart, setAutostart] = useState(false);
  const [autostartLoading, setAutostartLoading] = useState(false);

  // 选择新目录后先让用户确认是否迁移数据
  const [pendingDir, setPendingDir] = useState<string | null>(null);
  const [migrate, setMigrate] = useState(true);
  const [applying, setApplying] = useState(false);
  // 已写入配置、等待重启生效的新目录
  const [applied, setApplied] = useState<string | null>(null);

  const loadStorage = async () => {
    try {
      setStorage(await api.storageInfo());
    } catch (e) {
      message.error(errText(e));
    }
  };

  useEffect(() => {
    void loadStorage();
    api
      .autostartStatus()
      .then(setAutostart)
      .catch(() => {});
  }, []);

  const pickDir = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "选择数据存储目录",
        defaultPath: storage?.current,
      });
      if (typeof selected === "string") {
        setMigrate(true);
        setPendingDir(selected);
      }
    } catch (e) {
      message.error(errText(e) || "打开目录选择器失败");
    }
  };

  const applyDir = async (dir: string | null) => {
    setApplying(true);
    try {
      const r = await api.setStorageDir(dir, migrate);
      setPendingDir(null);
      if (!r.changed) {
        message.info("目录未变化");
        return;
      }
      setApplied(r.target);
      Modal.confirm({
        title: "数据目录已切换",
        content: (
          <div style={{ lineHeight: 1.8 }}>
            <div>
              新目录：<Text code>{r.target}</Text>
            </div>
            <div>已复制 {fmtBytes(r.copiedBytes)}（同名文件不覆盖）</div>
            <div>重启应用后生效。</div>
          </div>
        ),
        okText: "立即重启",
        cancelText: "稍后手动重启",
        onOk: () => api.restartApp(),
      });
    } catch (e) {
      message.error(errText(e) || "切换目录失败");
    } finally {
      setApplying(false);
    }
  };

  const restoreDefault = () => {
    setMigrate(true);
    setPendingDir(storage?.default ?? "");
  };

  const toggleAutostart = async (v: boolean) => {
    setAutostartLoading(true);
    try {
      await api.setAutostart(v);
      setAutostart(v);
      message.success(v ? "已开启开机自启动" : "已关闭开机自启动");
    } catch (e) {
      message.error(errText(e) || "设置开机自启失败");
    } finally {
      setAutostartLoading(false);
    }
  };

  return (
    <div style={{ padding: 16, maxWidth: 900 }}>
      <Card
        size="small"
        title={
          <Space>
            <FolderOpenOutlined />
            数据存储
          </Space>
        }
        style={{ marginBottom: 16 }}
      >
        <div style={{ lineHeight: 2 }}>
          <div>
            <Text type="secondary">当前目录：</Text>
            <Text code copyable>
              {storage?.current ?? "-"}
            </Text>
            {storage?.isDefault && (
              <Tag color="default" style={{ marginLeft: 8 }}>
                默认位置
              </Tag>
            )}
          </div>
          <div>
            <Text type="secondary">默认目录：</Text>
            <Text type="secondary">{storage?.default ?? "-"}</Text>
          </div>
        </div>
        <Divider style={{ margin: "12px 0" }} />
        {applied && !mobile && (
          <Alert
            type="success"
            showIcon
            style={{ marginBottom: 12 }}
            message={
              <span>
                已设置为 <Text code>{applied}</Text>，重启应用后生效。
              </span>
            }
          />
        )}
        {!mobile && (
          <Space wrap>
            <Button type="primary" icon={<FolderOpenOutlined />} onClick={pickDir}>
              更改目录
            </Button>
            <Button
              icon={<DesktopOutlined />}
              onClick={() =>
                api.openDataDir(storage?.current).catch((e) => message.error(errText(e)))
              }
            >
              打开当前目录
            </Button>
            <Button
              icon={<ReloadOutlined />}
              disabled={!storage || storage.isDefault}
              onClick={restoreDefault}
            >
              恢复默认
            </Button>
          </Space>
        )}
        <Paragraph type="secondary" style={{ marginTop: 12, marginBottom: 0, fontSize: 12 }}>
          {mobile
            ? "账号、设置、Token 凭证、用量库与备份都存放在应用私有沙盒目录中，仅本应用可访问。"
            : "账号、设置、Token 凭证、用量库与备份都存放在此目录。切换目录需重启应用生效；目标目录为空且不勾选迁移时，将从空白状态开始（旧数据仍保留在原位置）。"}
        </Paragraph>
      </Card>

      {!mobile && (
      <Card
        size="small"
        title={
          <Space>
            <SettingOutlined />
            启动与窗口
          </Space>
        }
        style={{ marginBottom: 16 }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 16,
            padding: "6px 0",
          }}
        >
          <div>
            <div>开机自启动</div>
            <Text type="secondary" style={{ fontSize: 12 }}>
              登录系统后自动运行 WorkMami（便于反代与自动签到常驻）
            </Text>
          </div>
          <Switch checked={autostart} loading={autostartLoading} onChange={toggleAutostart} />
        </div>
        <Divider style={{ margin: "8px 0" }} />
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 16,
            padding: "6px 0",
          }}
        >
          <div>
            <div>最小化到托盘</div>
            <Text type="secondary" style={{ fontSize: 12 }}>
              关闭窗口或最小化时收起到系统托盘，托盘图标左键恢复窗口、右键菜单可退出
            </Text>
          </div>
          <Switch
            checked={settings.minimizeToTray}
            onChange={(v) => setMinimizeToTray(v)}
          />
        </div>
        {settings.minimizeToTray && (
          <Alert
            type="info"
            showIcon
            style={{ marginTop: 12 }}
            message="关闭窗口后程序仍在后台运行，如需完全退出请使用托盘菜单的「退出 WorkMami」。"
          />
        )}
      </Card>
      )}

      <Card size="small" title="关于">
        <div style={{ lineHeight: 2 }}>
          <div>
            <Text type="secondary">版本：</Text>
            <Text>v{info?.version ?? "-"}</Text>
          </div>
          <div>
            <Text type="secondary">平台：</Text>
            <Text>{info?.platform ?? "-"}</Text>
          </div>
          <div>
            <Text type="secondary">版权/联系：</Text>
            <Text>VX sdqd6318</Text>
          </div>
          {!mobile && (
            <div>
              <Text type="secondary">WorkBuddy 目录：</Text>
              <Text code>{info?.paths.workbuddyHome ?? "-"}</Text>
            </div>
          )}
        </div>
        <Paragraph
          type="secondary"
          style={{ marginTop: 10, marginBottom: 0, fontSize: 12, lineHeight: 1.7 }}
        >
          本应用是基于开源项目 WorkMami（github.com/laycen/WorkMami-rebuild）修改的移动端版本，
          遵循 MIT 开源许可协议，保留原作者版权声明；iOS / Android 移动端适配与修改由 VX sdqd6318 完成。
        </Paragraph>
      </Card>

      <Modal
        open={pendingDir !== null}
        title="切换数据存储目录"
        confirmLoading={applying}
        okText="确认切换"
        cancelText="取消"
        onCancel={() => setPendingDir(null)}
        onOk={() => applyDir(pendingDir || null)}
      >
        <div style={{ lineHeight: 2 }}>
          <div>
            目标目录：<Text code>{pendingDir || "-"}</Text>
          </div>
          <div style={{ marginTop: 12 }}>
            <Switch
              size="small"
              checked={migrate}
              onChange={setMigrate}
              style={{ marginRight: 8 }}
            />
            将当前目录的数据复制到新目录（同名文件不覆盖）
          </div>
          <Alert
            type="warning"
            showIcon
            style={{ marginTop: 12 }}
            message="切换后需重启应用生效；原目录数据不会被删除。"
          />
        </div>
      </Modal>
    </div>
  );
}
