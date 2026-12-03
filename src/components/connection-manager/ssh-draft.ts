import type { SelectedSshFile, SshRequest } from "@/services/ssh-connections"

export interface SshDraft {
  enabled: boolean
  host: string
  port: string
  username: string
  method: "password" | "privateKey"
  password: string
  passphrase: string
  knownHosts?: SelectedSshFile
  privateKey?: SelectedSshFile
}

export const INITIAL_SSH_DRAFT: SshDraft = {
  enabled: false,
  host: "",
  port: "22",
  username: "",
  method: "password",
  password: "",
  passphrase: "",
}

export function buildSshRequest(draft: SshDraft): SshRequest | undefined {
  if (!draft.enabled) return undefined
  const port = Number(draft.port)
  if (!draft.host.trim() || !draft.username.trim() || !/^\d+$/.test(draft.port) ||
      !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error("请输入 SSH 主机、端口和用户名。")
  }
  const endpoint = {
    host: draft.host.trim(), port, username: draft.username.trim(),
    knownHostsToken: draft.knownHosts?.token,
  }
  if (draft.method === "password") {
    if (!draft.password) throw new Error("请输入 SSH 密码。")
    return { ...endpoint, authentication: { type: "password", password: draft.password } }
  }
  if (!draft.privateKey) throw new Error("请选择 SSH 私钥。")
  return {
    ...endpoint,
    authentication: {
      type: "privateKey",
      keyToken: draft.privateKey.token,
      passphrase: draft.passphrase || undefined,
    },
  }
}
