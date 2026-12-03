import { describe, expect, it } from "vitest"
import { buildSshRequest, INITIAL_SSH_DRAFT } from "./ssh-draft"

const enabled = { ...INITIAL_SSH_DRAFT, enabled: true, host: " bastion.local ", username: "user" }

describe("SSH connection requests", () => {
  it("omits SSH when disabled and validates inputs before connecting", () => {
    expect(buildSshRequest(INITIAL_SSH_DRAFT)).toBeUndefined()
    expect(() => buildSshRequest({ ...enabled, port: "65536" })).toThrow()
    expect(() => buildSshRequest(enabled)).toThrow()
    expect(() => buildSshRequest({ ...enabled, method: "privateKey" })).toThrow()
  })

  it("uses opaque file tokens and sends only the selected authentication method", () => {
    const result = buildSshRequest({
      ...enabled,
      method: "privateKey",
      password: "unused",
      passphrase: "key-passphrase",
      privateKey: { token: "key-token", name: "id_ed25519" },
      knownHosts: { token: "host-token", name: "known_hosts" },
    })
    expect(result).toEqual({
      host: "bastion.local", port: 22, username: "user", knownHostsToken: "host-token",
      authentication: { type: "privateKey", keyToken: "key-token", passphrase: "key-passphrase" },
    })
    expect(JSON.stringify(result)).not.toContain("id_ed25519")
  })
})
