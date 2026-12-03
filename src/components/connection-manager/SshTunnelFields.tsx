import { useState, type Dispatch, type SetStateAction } from "react"
import { Button } from "@/components/ui/button"
import { chooseSshFile, type SshFileKind } from "@/services/ssh-connections"
import { INITIAL_SSH_DRAFT, type SshDraft } from "./ssh-draft"

const inputClass = "w-full rounded border bg-background px-2 py-1"

export function SshTunnelFields({ draft, setDraft }: {
  draft: SshDraft
  setDraft: Dispatch<SetStateAction<SshDraft>>
}) {
  const [selecting, setSelecting] = useState(false)
  const [error, setError] = useState<string>()

  function update(change: Partial<SshDraft>) {
    setDraft(previous => ({ ...previous, ...change }))
  }

  async function pick(kind: SshFileKind) {
    setSelecting(true)
    setError(undefined)
    try {
      const selected = await chooseSshFile(kind)
      if (selected) update({ [kind]: selected })
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法选择 SSH 文件。")
    } finally {
      setSelecting(false)
    }
  }

  return (
    <fieldset className="space-y-2 rounded border p-2">
      <legend className="px-1">SSH 隧道</legend>
      <label className="flex items-center gap-2">
        <input
          type="checkbox"
          checked={draft.enabled}
          onChange={event => {
            if (event.target.checked) update({ enabled: true })
            else setDraft(INITIAL_SSH_DRAFT)
          }}
        />
        通过 SSH 连接
      </label>
      {draft.enabled && (
        <>
          <div className="grid grid-cols-[1fr_5rem] gap-2">
            <label>SSH 主机
              <input className={inputClass} required maxLength={253} value={draft.host}
                onChange={event => update({ host: event.target.value })} />
            </label>
            <label>SSH 端口
              <input className={inputClass} type="number" min={1} max={65535} required value={draft.port}
                onChange={event => update({ port: event.target.value })} />
            </label>
          </div>
          <label className="block">SSH 用户名
            <input className={inputClass} required maxLength={255} value={draft.username}
              onChange={event => update({ username: event.target.value })} />
          </label>
          <label className="block">认证方式
            <select className={inputClass} value={draft.method}
              onChange={event => update({
                method: event.target.value === "privateKey" ? "privateKey" : "password",
                password: "",
                passphrase: "",
                privateKey: undefined,
              })}>
              <option value="password">密码</option>
              <option value="privateKey">私钥</option>
            </select>
          </label>
          {draft.method === "password" ? (
            <label className="block">SSH 密码
              <input className={inputClass} type="password" autoComplete="off" required value={draft.password}
                onChange={event => update({ password: event.target.value })} />
            </label>
          ) : (
            <>
              <div className="flex items-center gap-2">
                <Button type="button" variant="outline" size="sm" disabled={selecting}
                  onClick={() => void pick("privateKey")}>选择私钥</Button>
                <span className="min-w-0 truncate">{draft.privateKey?.name || "未选择"}</span>
              </div>
              <label className="block">私钥口令
                <input className={inputClass} type="password" autoComplete="off" value={draft.passphrase}
                  onChange={event => update({ passphrase: event.target.value })} />
              </label>
            </>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <Button type="button" variant="outline" size="sm" disabled={selecting}
              onClick={() => void pick("knownHosts")}>选择 Known Hosts</Button>
            <span className="min-w-0 truncate">{draft.knownHosts?.name || "~/.ssh/known_hosts"}</span>
            {draft.knownHosts && (
              <Button type="button" variant="ghost" size="sm"
                onClick={() => update({ knownHosts: undefined })}>恢复默认</Button>
            )}
          </div>
          {error && <p role="alert" className="text-destructive">{error}</p>}
        </>
      )}
    </fieldset>
  )
}
