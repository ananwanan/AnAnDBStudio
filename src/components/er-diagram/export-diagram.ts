import {
  abbreviate, COLUMN_HEIGHT, graphBounds, HEADER_HEIGHT, NODE_WIDTH, nodeHeight, relationshipCurve,
  type EntityGraph, type Positions,
} from "./graph";

export const diagramColors = {
  background: "#f8fafc",
  table: "#ffffff",
  header: "#e2e8f0",
  border: "#94a3b8",
  text: "#0f172a",
  detail: "#475569",
  line: "#64748b",
};

export function svgDiagram(graph: EntityGraph, positions: Positions): string {
  const bounds = graphBounds(graph.entities, positions);
  const colors = diagramColors;
  const svgNamespace = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(svgNamespace, "svg");
  svg.setAttribute("viewBox", [bounds.x, bounds.y, bounds.width, bounds.height].join(" "));
  const set = (kind: string, attributes: Record<string, string | number>, text?: string) => {
    const element = document.createElementNS(svgNamespace, kind);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
    if (text !== undefined) element.textContent = text;
    svg.append(element);
  };
  set("rect", { ...bounds, fill: colors.background });
  const entities = new Map(graph.entities.map(entity => [entity.id, entity]));
  for (const relation of graph.relationships) {
    const curve = relationshipCurve(relation, entities, positions);
    if (!curve) continue;
    const [start, first, second, end] = curve;
    set("path", {
      d: `M ${start.x} ${start.y} C ${first.x} ${first.y} ${second.x} ${second.y} ${end.x} ${end.y}`,
      fill: "none", stroke: colors.line, "stroke-width": 2,
      ...(relation.logical ? { "stroke-dasharray": "7 5" } : {}),
    });
    set("circle", { cx: end.x, cy: end.y, r: 4, fill: colors.line });
  }
  for (const entity of graph.entities) {
    const point = positions[entity.id];
    if (!point) continue;
    const { x, y } = point;
    set("rect", { x, y, width: NODE_WIDTH, height: nodeHeight(entity), rx: 7, fill: colors.table, stroke: colors.border });
    set("rect", { x, y, width: NODE_WIDTH, height: HEADER_HEIGHT, rx: 7, fill: colors.header });
    set("text", { x: x + 11, y: y + 24, fill: colors.text, "font-family": "sans-serif", "font-size": 14 },
      abbreviate(`${entity.namespace}.${entity.name}`, 31));
    entity.columns.forEach((column, index) => {
      const prefix = column.primaryKeyPosition ? `PK${column.primaryKeyPosition} ` : "";
      set("text", {
        x: x + 11, y: y + HEADER_HEIGHT + index * COLUMN_HEIGHT + 15, fill: colors.detail,
        "font-family": "monospace", "font-size": 12,
      }, abbreviate(`${prefix}${column.name}  ${column.typeName}`, 33));
    });
  }
  return new XMLSerializer().serializeToString(svg);
}

export function pngDiagram(graph: EntityGraph, positions: Positions): string {
  const bounds = graphBounds(graph.entities, positions);
  const scale = Math.min(1, 4096 / bounds.width, 4096 / bounds.height, Math.sqrt(4_000_000 / (bounds.width * bounds.height)));
  if (scale < 0.2) throw new Error("图表过大，请缩小筛选范围或导出 SVG。");
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(bounds.width * scale);
  canvas.height = Math.ceil(bounds.height * scale);
  const context = canvas.getContext("2d");
  if (!context) throw new Error("无法初始化 PNG 画布。");
  const colors = diagramColors;
  context.scale(scale, scale);
  context.translate(-bounds.x, -bounds.y);
  context.fillStyle = colors.background;
  context.fillRect(bounds.x, bounds.y, bounds.width, bounds.height);
  const entities = new Map(graph.entities.map(entity => [entity.id, entity]));
  context.strokeStyle = colors.line;
  context.lineWidth = 2;
  for (const relation of graph.relationships) {
    const curve = relationshipCurve(relation, entities, positions);
    if (!curve) continue;
    const [start, first, second, end] = curve;
    context.setLineDash(relation.logical ? [7, 5] : []);
    context.beginPath();
    context.moveTo(start.x, start.y);
    context.bezierCurveTo(first.x, first.y, second.x, second.y, end.x, end.y);
    context.stroke();
    context.fillStyle = colors.line;
    context.beginPath();
    context.arc(end.x, end.y, 4, 0, Math.PI * 2);
    context.fill();
  }
  context.setLineDash([]);
  for (const entity of graph.entities) {
    const point = positions[entity.id];
    if (!point) continue;
    const { x, y } = point;
    context.fillStyle = colors.table;
    context.fillRect(x, y, NODE_WIDTH, nodeHeight(entity));
    context.strokeStyle = colors.border;
    context.lineWidth = 1;
    context.strokeRect(x, y, NODE_WIDTH, nodeHeight(entity));
    context.fillStyle = colors.header;
    context.fillRect(x, y, NODE_WIDTH, HEADER_HEIGHT);
    context.fillStyle = colors.text;
    context.font = "14px sans-serif";
    context.fillText(abbreviate(`${entity.namespace}.${entity.name}`, 31), x + 11, y + 24, NODE_WIDTH - 22);
    context.fillStyle = colors.detail;
    context.font = "12px monospace";
    entity.columns.forEach((column, index) => {
      const prefix = column.primaryKeyPosition ? `PK${column.primaryKeyPosition} ` : "";
      context.fillText(abbreviate(`${prefix}${column.name}  ${column.typeName}`, 33), x + 11,
        y + HEADER_HEIGHT + index * COLUMN_HEIGHT + 15, NODE_WIDTH - 22);
    });
  }
  const url = canvas.toDataURL("image/png");
  if (!url.startsWith("data:image/png;base64,")) throw new Error("无法编码 PNG 图表。");
  return url.slice("data:image/png;base64,".length);
}
