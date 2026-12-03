import { useState } from "react";
import { Button } from "@/components/ui/button";
import type { Entity, Relationship } from "./graph";

const fieldClass = "max-w-48 rounded border border-input bg-background px-2 py-1 text-xs";

interface Props {
  entities: readonly Entity[];
  relationships: readonly Relationship[];
  add: (relationship: Relationship) => void;
  remove: (id: string) => void;
}

export function LogicalRelationshipForm({ entities, relationships, add, remove }: Props) {
  const [expanded, setExpanded] = useState(false);
  const [source, setSource] = useState("");
  const [target, setTarget] = useState("");
  const [sourceColumn, setSourceColumn] = useState("");
  const [targetColumn, setTargetColumn] = useState("");
  const sourceEntity = entities.find(entity => entity.id === source);
  const targetEntity = entities.find(entity => entity.id === target);
  const valid = sourceEntity?.columns.some(column => column.name === sourceColumn) &&
    targetEntity?.columns.some(column => column.name === targetColumn);
  const logical = relationships.filter(relation => relation.logical);
  const duplicate = logical.some(relation => relation.source === source && relation.target === target &&
    relation.sourceColumns[0] === sourceColumn && relation.targetColumns[0] === targetColumn);
  const tableOptions = entities.map(entity => <option key={entity.id} value={entity.id}>{entity.namespace}.{entity.name}</option>);

  return <details className="text-xs" onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary className="w-fit cursor-pointer text-muted-foreground">逻辑关系（本次会话）</summary>
    {expanded && <form className="flex flex-wrap items-center gap-2 py-2" onSubmit={event => {
      event.preventDefault();
      if (!valid || duplicate || logical.length >= 256) return;
      add({ id: crypto.randomUUID(), source, target, sourceColumns: [sourceColumn], targetColumns: [targetColumn], logical: true });
    }}>
      <select className={fieldClass} aria-label="逻辑关系源表" value={source} onChange={event => {
        setSource(event.target.value);
        setSourceColumn("");
      }}><option value="">源表</option>{tableOptions}</select>
      <select className={fieldClass} aria-label="逻辑关系源列" value={sourceColumn} onChange={event => setSourceColumn(event.target.value)}>
        <option value="">源列</option>{sourceEntity?.columns.map(column => <option key={column.name}>{column.name}</option>)}
      </select>
      <select className={fieldClass} aria-label="逻辑关系目标表" value={target} onChange={event => {
        setTarget(event.target.value);
        setTargetColumn("");
      }}><option value="">目标表</option>{tableOptions}</select>
      <select className={fieldClass} aria-label="逻辑关系目标列" value={targetColumn} onChange={event => setTargetColumn(event.target.value)}>
        <option value="">目标列</option>{targetEntity?.columns.map(column => <option key={column.name}>{column.name}</option>)}
      </select>
      <Button size="xs" variant="outline" type="submit" disabled={!valid || duplicate || logical.length >= 256}>添加逻辑关系</Button>
    </form>}
    {expanded && logical.length > 0 && <ul className="max-h-32 overflow-auto">
      {logical.map(relation => {
        const from = entities.find(entity => entity.id === relation.source);
        const to = entities.find(entity => entity.id === relation.target);
        return <li className="flex items-center gap-2" key={relation.id}>
          <span className="min-w-0 truncate">{from?.name}.{relation.sourceColumns[0]} → {to?.name}.{relation.targetColumns[0]}</span>
          <Button type="button" size="xs" variant="ghost" onClick={() => remove(relation.id)}>移除逻辑关系</Button>
        </li>;
      })}
    </ul>}
  </details>;
}
