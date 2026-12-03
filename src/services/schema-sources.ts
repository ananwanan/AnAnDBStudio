import type { RemoteSchemaSnapshot } from "./remote-database";

export interface RemoteSchemaSource {
  id: string;
  label: string;
  scope: string;
  dialect: "postgresql" | "mysql" | "mariadb";
  load: () => Promise<RemoteSchemaSnapshot>;
}
