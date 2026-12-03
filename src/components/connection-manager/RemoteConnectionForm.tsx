import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { testRemoteConnection, type RemoteConnectionRequest, type RemoteDialect } from "@/services/remote-database";
import { addRemoteConnection } from "@/stores/remote-workspace";
import { SshTunnelFields } from "./SshTunnelFields";
import { buildSshRequest, INITIAL_SSH_DRAFT } from "./ssh-draft";

const control = "mt-1 w-full rounded border bg-background px-2 py-1";

export function RemoteConnectionForm({ pending, onPending, onClose }: {
  pending: boolean;
  onPending: (pending: boolean) => void;
  onClose: () => void;
}) {
  const [dialect, setDialect] = useState<RemoteDialect>("postgresql");
  const [host, setHost] = useState("localhost");
  const [port, setPort] = useState("5432");
  const [database, setDatabase] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [tls, setTls] = useState(true);
  const [ssh, setSsh] = useState(INITIAL_SSH_DRAFT);
  const [credentialMode, setCredentialMode] = useState("once");
  const [timeout, setTimeoutValue] = useState("10");
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const valid = host.trim() && database && username && Number.isInteger(Number(port)) &&
    Number(port) >= 1 && Number(port) <= 65535 &&
    Number.isFinite(Number(timeout)) && Number(timeout) >= 1 && Number(timeout) <= 60 &&
    (credentialMode !== "store" || password);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!valid || pending) return;
    if (!tls && !window.confirm("已关闭 TLS，数据库流量和凭据可能在网络上暴露。继续连接？")) return;
    const button = (event.nativeEvent as SubmitEvent).submitter;
    const test = button?.getAttribute("value") === "test";
    const request: RemoteConnectionRequest = {
      dialect,
      config: { host: host.trim(), port: Number(port), database, username, tls, connectTimeoutMs: Math.round(1000 * Number(timeout)) },
      password: credentialMode !== "saved" && password !== "" ? password : null,
      rememberPassword: credentialMode === "store",
      useSavedPassword: credentialMode === "saved",
    };
    setNotice("");
    setError("");
    onPending(true);
    try {
      const tunnel = buildSshRequest(ssh);
      if (test) {
        const connection = await testRemoteConnection(request, tunnel);
        setNotice(`连接成功 · ${connection.info.version}`);
      } else {
        await addRemoteConnection(request, tunnel);
        setPassword("");
        setSsh(INITIAL_SSH_DRAFT);
        onClose();
      }
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "远程数据库连接失败。");
    } finally {
      onPending(false);
    }
  }

  return <form onSubmit={event => void submit(event)}>
    <fieldset disabled={pending} className="grid grid-cols-2 gap-3 text-sm">
      <label>数据库引擎
        <select className={control} value={dialect} onChange={event => {
          const selected = event.target.value as RemoteDialect;
          setDialect(selected);
          setPort(selected === "postgresql" ? "5432" : "3306");
        }}>
          <option value="postgresql">PostgreSQL</option>
          <option value="mysql">MySQL</option>
          <option value="mariadb">MariaDB</option>
        </select>
      </label>
      <label>数据库名<input className={control} value={database} onChange={event => setDatabase(event.target.value)} maxLength={255} required /></label>
      <label>主机<input className={control} value={host} onChange={event => setHost(event.target.value)} maxLength={253} required /></label>
      <label>端口<input className={control} type="number" min="1" max="65535" value={port} onChange={event => setPort(event.target.value)} required /></label>
      <label>用户名<input className={control} value={username} onChange={event => setUsername(event.target.value)} maxLength={255} required /></label>
      <label>连接超时（秒）<input className={control} type="number" min="1" max="60" value={timeout} onChange={event => setTimeoutValue(event.target.value)} required /></label>
      <label>凭据
        <select className={control} value={credentialMode} onChange={event => { setCredentialMode(event.target.value); setPassword(""); }}>
          <option value="once">仅此会话</option>
          <option value="store">保存到系统凭据存储</option>
          <option value="saved">读取已保存密码</option>
        </select>
      </label>
      <label>密码<input className={control} type="password" autoComplete="off" maxLength={4096}
        disabled={credentialMode === "saved"} value={password} onChange={event => setPassword(event.target.value)} /></label>
      <label className="col-span-2 flex items-center gap-2">
        <input type="checkbox" checked={tls} onChange={event => setTls(event.target.checked)} />
        启用 TLS 并验证服务器证书
      </label>
    </fieldset>
    <fieldset disabled={pending} className="mt-3 text-sm">
      <SshTunnelFields draft={ssh} setDraft={setSsh} />
    </fieldset>
    {notice && <p role="status" className="mt-3 text-sm">{notice}</p>}
    {error && <p role="alert" className="mt-3 text-sm text-destructive">{error}</p>}
    <div className="mt-5 flex justify-end gap-2">
      <Button type="button" variant="outline" disabled={pending} onClick={onClose}>取消</Button>
      <Button type="submit" variant="outline" value="test" disabled={pending || !valid}>测试连接</Button>
      <Button type="submit" value="open" disabled={pending || !valid}>{pending ? "连接中…" : "连接"}</Button>
    </div>
  </form>;
}
