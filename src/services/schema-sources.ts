import type { RemoteEntitySnapshot } from "@/components/er-diagram/graph";
import type { CompareSnapshot } from "@/components/schema-compare/compare";

export interface RemoteSchemaSource {
  id: string;
  label: string;
  scope: string;
  dialect: "postgresql" | "mysql" | "mariadb";
  load: () => Promise<RemoteEntitySnapshot & CompareSnapshot & { namespaces: readonly string[] }>;
}
