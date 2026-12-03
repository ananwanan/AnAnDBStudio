import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { getRemoteDefinition, type RemoteSchemaObject } from "@/services/remote-database";
import {
  applyMySqlDdl, planMySqlDdl, type MySqlColumnDefinition, type MySqlColumnType,
  type MySqlDdlChange, type MySqlDdlPlan, type MySqlDdlRequest,
} from "@/services/mysql-mutations";

export type DesignerTarget =
  | { kind: "createDatabase" | "createTable" | "createView"; namespace: string }
  | { kind: "object"; namespace: string; object: RemoteSchemaObject };

interface Props {
  connection: string;
  target: DesignerTarget;
  onClose: () => void;
  onApplied: () => void;
}

type Kind = MySqlDdlChange["kind"];
type Engine = Extract<MySqlDdlChange, { kind: "createTable" }>["engine"];
type ReferenceAction = Extract<MySqlDdlChange, { kind: "addForeignKey" }>["onDelete"];

const control = "w-full min-w-0 rounded border bg-background px-2 py-1";
const labels: Record<Kind, string> = {
  createDatabase: "创建数据库", createTable: "建表", renameTable: "重命名表", dropTable: "删除表",
  createView: "创建视图", replaceView: "修改视图", createTrigger: "创建触发器", dropView: "删除视图", dropTrigger: "删除触发器", addColumn: "新增字段", renameColumn: "重命名字段",
  dropColumn: "删除字段", createIndex: "创建索引", dropIndex: "删除索引",
  addForeignKey: "添加外键", dropForeignKey: "删除外键",
};

function operations(target: DesignerTarget): Kind[] {
  if (target.kind !== "object") return [target.kind];
  switch (target.object.kind) {
    case "view": return ["replaceView", "dropView"];
    case "trigger": return ["dropTrigger"];
    default: return ["renameTable", "addColumn", "renameColumn", "dropColumn", "createIndex", "dropIndex", "addForeignKey", "dropForeignKey", "createTrigger", "dropTable"];
  }
}

const freshColumn = (): MySqlColumnDefinition => ({
  name: "", dataType: { type: "integer", unsigned: false }, nullable: false, autoIncrement: false,
});

function starterType(type: MySqlColumnType["type"]): MySqlColumnType {
  switch (type) {
    case "integer":
    case "bigInt": return { type, unsigned: false };
    case "varchar":
    case "varbinary": return { type, length: 255 };
    case "decimal": return { type, precision: 16, scale: 4 };
    default: return { type };
  }
}

function ColumnFields({ column, onUpdate }: { column: MySqlColumnDefinition; onUpdate: (value: MySqlColumnDefinition) => void }) {
  const type = column.dataType;
  const updateType = (dataType: MySqlColumnType) => onUpdate({ ...column, dataType });
  return <div className="flex flex-wrap items-end gap-2 rounded border p-2">
    <label className="flex-1">字段名称
      <input className={control} required maxLength={64} value={column.name}
        onChange={event => onUpdate({ ...column, name: event.target.value })} />
    </label>
    <label>类型<select className={control} value={type.type} onChange={event => updateType(starterType(event.target.value as MySqlColumnType["type"]))}>
      <option value="integer">INT</option><option value="bigInt">BIGINT</option><option value="boolean">BOOLEAN</option>
      <option value="decimal">DECIMAL</option><option value="varchar">VARCHAR</option><option value="varbinary">VARBINARY</option>
      <option value="text">TEXT</option><option value="blob">BLOB</option><option value="date">DATE</option>
      <option value="dateTime">DATETIME</option><option value="timestamp">TIMESTAMP</option><option value="json">JSON</option>
    </select></label>
    {(type.type === "integer" || type.type === "bigInt") && <label>
      <input type="checkbox" checked={type.unsigned} onChange={event => updateType({ ...type, unsigned: event.target.checked })} /> UNSIGNED
    </label>}
    {(type.type === "varchar" || type.type === "varbinary") && <label>长度
      <input className={control} type="number" required min={1} max={65535} value={type.length}
        onChange={event => updateType({ ...type, length: Number(event.target.value) })} />
    </label>}
    {type.type === "decimal" && <>
      <label>精度<input className={control} type="number" required min={1} max={65} value={type.precision}
        onChange={event => updateType({ ...type, precision: Number(event.target.value) })} /></label>
      <label>小数位<input className={control} type="number" required min={0} max={38} value={type.scale}
        onChange={event => updateType({ ...type, scale: Number(event.target.value) })} /></label>
    </>}
    <label><input type="checkbox" checked={column.nullable}
      onChange={event => onUpdate({ ...column, nullable: event.target.checked })} /> NULL</label>
    <label><input type="checkbox" checked={column.autoIncrement}
      onChange={event => onUpdate({ ...column, autoIncrement: event.target.checked })} /> AUTO_INCREMENT</label>
  </div>;
}

export function MySqlDesigner({ connection, target, onClose, onApplied }: Props) {
  const [kind, setKind] = useState<Kind>(() => operations(target)[0]);
  const [columns, setColumns] = useState<MySqlColumnDefinition[]>([freshColumn()]);
  const [primaryKey, setPrimaryKey] = useState<number[]>([]);
  const [review, setReview] = useState<{ request: MySqlDdlRequest; plan: MySqlDdlPlan }>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const isNew = kind === "createTable" || kind === "createDatabase" || kind === "createView";
  const object = target.kind === "object" ? target.object : undefined;
  const heading = object ? `${object.namespace}.${object.name}` : labels[kind];

  async function preview(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const form = new FormData(event.currentTarget);
    const text = (name: string) => String(form.get(name) ?? "");
    const list = (name: string) => text(name).split(",").map(value => value.trim()).filter(Boolean);
    const options = { charset: text("charset") || null, collation: text("collation") || null };
    let change: MySqlDdlChange;
    switch (kind) {
      case "createDatabase":
        change = { kind, ...options }; break;
      case "createTable":
        change = { kind, columns, primaryKey: primaryKey.map(index => columns[index].name), engine: text("engine") as Engine, ...options }; break;
      case "createView":
      case "replaceView":
        change = { kind, selectSql: text("selectSql") }; break;
      case "createTrigger": {
        const type = text("literalType") as "null" | "integer" | "text";
        change = { kind, triggerName: text("triggerName"), event: text("event") as "beforeInsert" | "beforeUpdate",
          column: text("column"), value: type === "null" ? { type } : { type, value: text("literalValue") } };
        break;
      }
      case "renameTable":
        change = { kind, newName: text("newName") }; break;
      case "renameColumn":
        change = { kind, column: text("column"), newName: text("newName") }; break;
      case "addColumn":
        change = { kind, column: columns[0] }; break;
      case "dropColumn":
        change = { kind, column: text("column") }; break;
      case "createIndex":
        change = { kind, indexName: text("indexName"), unique: form.has("unique"),
          columns: list("columns").map(name => ({ name, descending: form.has("descending") })) }; break;
      case "dropIndex":
        change = { kind, indexName: text("indexName") }; break;
      case "addForeignKey":
        change = { kind, constraintName: text("constraint"), columns: list("columns"),
          referencedNamespace: text("referenceNamespace"), referencedTable: text("referenceTable"),
          referencedColumns: list("referenceColumns"), onDelete: text("onDelete") as ReferenceAction }; break;
      case "dropForeignKey":
        change = { kind, constraintName: text("constraint") }; break;
      default:
        change = { kind };
    }
    setReview(undefined);
    setError("");
    setBusy(true);
    try {
      const expectedDefinition = object ? await getRemoteDefinition(connection, object) : null;
      if (object && expectedDefinition === null) throw new Error("无法读取当前定义，结构修改已停止。");
      const request = { namespace: target.namespace, name: object?.name ?? text("name"), expectedDefinition, change };
      setReview({ request, plan: await planMySqlDdl(connection, request) });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法生成迁移预览。");
    } finally {
      setBusy(false);
    }
  }

  async function apply() {
    if (!review || busy || !window.confirm(`${review.plan.affectedObject} 的 DDL 会独立提交。确认执行？`)) return;
    setBusy(true);
    setError("");
    try {
      await applyMySqlDdl(connection, review.request);
      onApplied();
      onClose();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "未能确认结构修改结果，请刷新后核对。");
      setReview(undefined);
    } finally {
      setBusy(false);
    }
  }

  return <section className="rounded border bg-card p-3 text-sm" aria-label="MySQL 结构设计">
    <h3 className="mb-2 break-all font-semibold">{heading}</h3>
    <form onSubmit={event => void preview(event)} onChange={() => setReview(undefined)} className="space-y-2">
      <fieldset disabled={busy} className="space-y-2">
        {operations(target).length > 1 && <label>操作
          <select className={control} value={kind} onChange={event => setKind(event.target.value as Kind)}>
            {operations(target).map(operation => <option key={operation} value={operation}>{labels[operation]}</option>)}
          </select>
        </label>}
        {isNew && <label>名称<input className={control} name="name" required maxLength={64} /></label>}
        {(kind === "createTable" || kind === "createDatabase") && <div className="grid grid-cols-2 gap-2">
          <label>字符集<input className={control} name="charset" placeholder="utf8mb4" /></label>
          <label>排序规则<input className={control} name="collation" placeholder="utf8mb4_bin" /></label>
        </div>}
        {(kind === "createView" || kind === "replaceView") && <label>查询
          <textarea className={control} name="selectSql" rows={4} maxLength={262144} required placeholder="SELECT …" />
        </label>}
        {kind === "createTrigger" && <>
          <label>触发器名称<input className={control} name="triggerName" required maxLength={64} /></label>
          <label>事件<select className={control} name="event">
            <option value="beforeInsert">BEFORE INSERT</option><option value="beforeUpdate">BEFORE UPDATE</option>
          </select></label>
          <label>赋值字段<select className={control} name="column">
            {object?.columns.map(column => <option key={column.name}>{column.name}</option>)}
          </select></label>
          <label>值类型<select className={control} name="literalType">
            <option value="text">TEXT</option><option value="integer">INTEGER</option><option value="null">NULL</option>
          </select></label>
          <label>常量<input className={control} name="literalValue" maxLength={65536} /></label>
        </>}
        {(kind === "renameTable" || kind === "renameColumn") &&
          <label>新名称<input className={control} name="newName" required maxLength={64} /></label>}
        {(kind === "renameColumn" || kind === "dropColumn") && <label>字段<select className={control} name="column">
          {object?.columns.map(column => <option key={column.name}>{column.name}</option>)}
        </select></label>}
        {kind === "createTable" && <label>存储引擎<select className={control} name="engine">
          <option value="innoDb">InnoDB</option><option value="myIsam">MyISAM</option><option value="memory">MEMORY</option>
        </select></label>}
        {(kind === "createTable" || kind === "addColumn") && columns.slice(0, kind === "addColumn" ? 1 : undefined).map((column, index) =>
          <div key={index} className="space-y-1">
            <ColumnFields column={column} onUpdate={value => setColumns(previous => previous.map((entry, position) => position === index ? value : entry))} />
            {kind === "createTable" && <label><input type="checkbox" checked={primaryKey.includes(index)} onChange={event => {
              setPrimaryKey(previous => event.target.checked ? [...previous, index] : previous.filter(position => position !== index));
            }} /> 主键{primaryKey.includes(index) ? ` ${primaryKey.indexOf(index) + 1}` : ""}</label>}
            {kind === "createTable" && columns.length > 1 && <Button type="button" size="xs" variant="ghost" onClick={() => {
              setColumns(previous => previous.filter((_, position) => position !== index));
              setPrimaryKey(previous => previous.filter(position => position !== index).map(position => position > index ? position - 1 : position));
              setReview(undefined);
            }}>移除</Button>}
          </div>,
        )}
        {kind === "createTable" && <Button type="button" size="xs" variant="outline" disabled={columns.length >= 256} onClick={() => {
          setColumns(previous => [...previous, freshColumn()]);
          setReview(undefined);
        }}>新增字段</Button>}
        {(kind === "createIndex" || kind === "dropIndex") && <label>索引名<input className={control} name="indexName" required maxLength={64} /></label>}
        {(kind === "createIndex" || kind === "addForeignKey") &&
          <label>字段（逗号分隔）<input className={control} name="columns" required /></label>}
        {kind === "createIndex" && <div className="flex gap-3">
          <label><input type="checkbox" name="unique" /> UNIQUE</label>
          <label><input type="checkbox" name="descending" /> 降序</label>
        </div>}
        {(kind === "addForeignKey" || kind === "dropForeignKey") && <label>约束名<input className={control} name="constraint" required /></label>}
        {kind === "addForeignKey" && <>
          <label>目标数据库<input className={control} name="referenceNamespace" defaultValue={target.namespace} required /></label>
          <label>目标表<input className={control} name="referenceTable" required /></label>
          <label>目标字段（逗号分隔）<input className={control} name="referenceColumns" required /></label>
          <label>删除目标行时<select className={control} name="onDelete">
            <option value="restrict">RESTRICT</option><option value="cascade">CASCADE</option>
            <option value="setNull">SET NULL</option><option value="noAction">NO ACTION</option>
          </select></label>
        </>}
        <div className="flex gap-2">
          <Button type="submit" size="sm">预览 DDL</Button>
          <Button type="button" size="sm" variant="outline" onClick={onClose}>关闭</Button>
        </div>
      </fieldset>
    </form>
    {review && <div className="mt-2 space-y-2">
      <pre className="max-h-60 overflow-auto whitespace-pre-wrap rounded bg-muted p-2">{review.plan.sql}</pre>
      <p>此语句独立提交。{review.plan.risk === "dataLoss" ? "该操作会删除数据。" : review.plan.risk === "tableRewrite" ? "服务器可能重建或锁定表。" : ""}</p>
      <Button type="button" size="sm" disabled={busy} variant={review.plan.risk === "dataLoss" ? "destructive" : "default"}
        onClick={() => void apply()}>确认执行</Button>
    </div>}
    {error && <p role="alert" className="mt-2 text-destructive">{error}</p>}
  </section>;
}
