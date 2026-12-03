import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { Button } from "@/components/ui/button";
import {
  abbreviate, COLUMN_HEIGHT, HEADER_HEIGHT, NODE_WIDTH, nodeHeight, relationshipCurve,
  type Bounds, type Entity, type EntityGraph, type Point, type Positions,
} from "./graph";

type Drag = {
  pointerId: number;
  at: Point;
  origin: Point;
  scale: number;
  entity: string | null;
};

interface Props {
  graph: EntityGraph;
  positions: Positions;
  bounds: Bounds;
  view: Bounds;
  setView: (view: Bounds) => void;
  setPosition: (id: string, point: Point) => void;
  selectedId: string | null;
  select: (id: string | null) => void;
  openDesigner?: (entity: Entity) => void;
}

function viewBox(rect: Bounds) {
  return `${rect.x} ${rect.y} ${rect.width} ${rect.height}`;
}

function screenPoint(svg: SVGSVGElement, x: number, y: number): Point | null {
  const matrix = svg.getScreenCTM();
  if (!matrix) return null;
  const point = svg.createSVGPoint();
  point.x = x;
  point.y = y;
  return point.matrixTransform(matrix.inverse());
}

export function DiagramCanvas({ graph, positions, bounds, view, setView, setPosition, selectedId, select, openDesigner }: Props) {
  const svgRef = useRef<SVGSVGElement>(null);
  const dragRef = useRef<Drag | null>(null);
  const [relationId, setRelationId] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const entities = useMemo(() => new Map(graph.entities.map(entity => [entity.id, entity])), [graph]);
  const foreignColumns = useMemo(() => {
    const columnsByEntity = new Map<string, Set<string>>();
    for (const item of graph.relationships) {
      if (item.logical) continue;
      const columns = columnsByEntity.get(item.source) ?? new Set<string>();
      for (const name of item.sourceColumns) columns.add(name);
      columnsByEntity.set(item.source, columns);
    }
    return columnsByEntity;
  }, [graph]);
  const relation = graph.relationships.find(item => item.id === relationId);
  const relatedIds = useMemo(() => {
    const ids = new Set<string>();
    for (const item of graph.relationships) {
      if (item.id === relationId || item.source === selectedId || item.target === selectedId) {
        ids.add(item.source);
        ids.add(item.target);
      }
    }
    return ids;
  }, [graph, selectedId, relationId]);

  function zoom(scale: number, anchor: Point) {
    const width = Math.max(240, Math.min(1_000_000, view.width * scale));
    const height = view.height * (width / view.width);
    setView({
      x: anchor.x - (anchor.x - view.x) * width / view.width,
      y: anchor.y - (anchor.y - view.y) * height / view.height,
      width,
      height,
    });
  }

  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    function onWheel(event: WheelEvent) {
      if (!svg) return;
      const anchor = screenPoint(svg, event.clientX, event.clientY);
      if (!anchor) return;
      event.preventDefault();
      zoom(event.deltaY > 0 ? 1.16 : 0.86, anchor);
    }
    svg.addEventListener("wheel", onWheel, { passive: false });
    return () => svg.removeEventListener("wheel", onWheel);
  });

  function startDrag(event: PointerEvent<SVGElement>, id: string | null) {
    const svg = svgRef.current;
    const scale = svg?.getScreenCTM()?.a;
    if (event.button !== 0 || !svg || !scale) return;
    const origin = id ? positions[id] : view;
    if (!origin) return;
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = { pointerId: event.pointerId, at: { x: event.clientX, y: event.clientY }, origin, scale, entity: id };
    select(id);
    setRelationId(null);
  }

  function moveDrag(event: PointerEvent<SVGSVGElement>) {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    const x = (event.clientX - drag.at.x) / drag.scale;
    const y = (event.clientY - drag.at.y) / drag.scale;
    if (!dragging && Math.hypot(event.clientX - drag.at.x, event.clientY - drag.at.y) < 3) return;
    if (!dragging) setDragging(true);
    if (drag.entity) setPosition(drag.entity, { x: drag.origin.x + x, y: drag.origin.y + y });
    else setView({ ...view, x: drag.origin.x - x, y: drag.origin.y - y });
  }

  function endDrag(event: PointerEvent<SVGSVGElement>) {
    if (dragRef.current?.pointerId !== event.pointerId) return;
    dragRef.current = null;
    setDragging(false);
  }

  function recenter(point: Point) {
    setView({ ...view, x: point.x - view.width / 2, y: point.y - view.height / 2 });
  }

  const center = { x: view.x + view.width / 2, y: view.y + view.height / 2 };
  return (
    <div className="relative min-h-56 flex-1 overflow-hidden bg-muted/35">
      <svg ref={svgRef} role="group" aria-label="实体关系图画布" tabIndex={0}
        className={`h-full w-full touch-none select-none ${dragging ? "cursor-grabbing" : "cursor-grab"}`}
        viewBox={viewBox(view)} onPointerDown={event => startDrag(event, null)}
        onPointerMove={moveDrag} onLostPointerCapture={endDrag} onPointerCancel={endDrag} onPointerUp={endDrag}
        onKeyDown={event => {
          const step = Math.max(20, view.width / 16);
          const directions: Record<string, Point> = {
            ArrowLeft: { x: -step, y: 0 }, ArrowRight: { x: step, y: 0 },
            ArrowUp: { x: 0, y: -step }, ArrowDown: { x: 0, y: step },
          };
          const move = directions[event.key];
          if (move && event.target === event.currentTarget) {
            event.preventDefault();
            setView({ ...view, x: view.x + move.x, y: view.y + move.y });
          }
        }}>
        {graph.relationships.map(item => {
          const curve = relationshipCurve(item, entities, positions);
          if (!curve) return null;
          const [from, a, b, to] = curve;
          const highlighted = item.id === relationId || item.source === selectedId || item.target === selectedId;
          const path = `M ${from.x} ${from.y} C ${a.x} ${a.y} ${b.x} ${b.y} ${to.x} ${to.y}`;
          const label = `${item.logical ? "逻辑关系 · " : ""}${entities.get(item.source)?.name} (${item.sourceColumns.join(", ")}) → ${entities.get(item.target)?.name} (${item.targetColumns.map(name => name ?? "?").join(", ")})`;
          return <g key={item.id} aria-label={label} role="button" tabIndex={0} className="cursor-pointer"
            onPointerDown={event => event.stopPropagation()}
            onClick={() => { select(null); setRelationId(item.id); }}
            onKeyDown={event => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                select(null);
                setRelationId(item.id);
              }
            }}>
            <title>{label}</title>
            <path d={path} fill="none" stroke="transparent" strokeWidth={14} />
            <path d={path} fill="none" className={highlighted ? "stroke-primary" : "stroke-muted-foreground"} strokeWidth={highlighted ? 3 : 1.5} strokeDasharray={item.logical ? "7 5" : undefined} />
            <circle cx={to.x} cy={to.y} r={highlighted ? 4 : 3} className={highlighted ? "fill-primary" : "fill-muted-foreground"} />
          </g>;
        })}
        {graph.entities.map(entity => {
          const point = positions[entity.id];
          if (!point) return null;
          const selected = entity.id === selectedId;
          const keys = foreignColumns.get(entity.id);
          return <g key={entity.id} transform={`translate(${point.x} ${point.y})`}
            role="button" aria-label={`${entity.namespace}.${entity.name}`} aria-pressed={selected} tabIndex={0}
            className="cursor-pointer focus-visible:outline-none focus-visible:[&>rect:first-of-type]:stroke-ring"
            onPointerDown={event => startDrag(event, entity.id)}
            onDoubleClick={() => openDesigner?.(entity)}
            onKeyDown={event => {
              if (event.key === "Enter") { select(entity.id); setRelationId(null); openDesigner?.(entity); }
              if (event.key === " ") { event.preventDefault(); select(entity.id); setRelationId(null); }
            }}>
            <title>{entity.namespace}.{entity.name}</title>
            <rect width={NODE_WIDTH} height={nodeHeight(entity)} rx={8}
              className={selected || relatedIds.has(entity.id) ? "fill-card stroke-primary" : "fill-card stroke-border"}
              strokeWidth={selected ? 3 : 1.5} />
            <rect x={1} y={1} width={NODE_WIDTH - 2} height={HEADER_HEIGHT} rx={7} className="fill-muted" />
            <text x={12} y={25} className="fill-card-foreground text-[14px] font-semibold">
              {abbreviate(`${entity.namespace}.${entity.name}`, 32)}
            </text>
            {entity.columns.map((column, index) => {
              const identity = [column.primaryKeyPosition && `PK${column.primaryKeyPosition}`, keys?.has(column.name) && "FK"].filter(Boolean).join(" ");
              return <text key={column.name} x={12} y={HEADER_HEIGHT + COLUMN_HEIGHT * index + 15}
                className="fill-muted-foreground font-mono text-xs">
                <title>{column.name} {column.typeName} {identity}</title>
                {abbreviate(`${identity ? identity + " " : ""}${column.name}  ${column.typeName}`, 34)}
              </text>;
            })}
          </g>;
        })}
      </svg>
      <div className="absolute left-2 top-2 flex gap-1 rounded border bg-card p-1">
        <Button size="sm" variant="ghost" aria-label="放大" onClick={() => zoom(0.78, center)}>+</Button>
        <Button size="sm" variant="ghost" aria-label="缩小" onClick={() => zoom(1.28, center)}>−</Button>
        <Button size="sm" variant="ghost" onClick={() => setView(bounds)}>适应画布</Button>
      </div>
      {relation && <div className="absolute bottom-2 left-2 max-w-[50%] break-words rounded border bg-card px-2 py-1 text-xs">
        {relation.logical && "逻辑关系 · "}{relation.sourceColumns.join(", ")} → {relation.targetColumns.map(name => name ?? "?").join(", ")}
      </div>}
      {graph.entities.length > 0 && <svg role="button" aria-label="实体关系图缩略图，单击定位画布"
        className="absolute bottom-2 right-2 h-24 w-36 cursor-crosshair rounded border bg-card p-1 sm:h-28 sm:w-44"
        viewBox={viewBox(bounds)} tabIndex={0} onKeyDown={event => { if (event.key === "Enter") setView(bounds); }}
        onClick={event => {
          const point = screenPoint(event.currentTarget, event.clientX, event.clientY);
          if (point) recenter(point);
        }}>
        {graph.entities.map(entity => {
          const point = positions[entity.id];
          return point && <rect key={entity.id} x={point.x} y={point.y} width={NODE_WIDTH}
            height={nodeHeight(entity)} className="fill-muted-foreground" />;
        })}
        <rect x={view.x} y={view.y} width={view.width} height={view.height} fill="none"
          className="stroke-primary" vectorEffect="non-scaling-stroke" strokeWidth={2} />
      </svg>}
    </div>
  );
}
