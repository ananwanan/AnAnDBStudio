import { invokeIpc } from "./ipc"

export type SshFileKind = "knownHosts" | "privateKey"

export interface SelectedSshFile {
  token: string
  name: string
}

type Authentication =
  | { type: "password"; password: string }
  | { type: "privateKey"; keyToken: string; passphrase?: string }

export interface SshRequest {
  host: string
  port: number
  username: string
  knownHostsToken?: string
  authentication: Authentication
}

export function chooseSshFile(kind: SshFileKind) {
  return invokeIpc("choose_ssh_file", { kind })
}
