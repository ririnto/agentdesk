import { visualizationDrawingBuffer } from "@schema-stage/web";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import * as T from "three";

export type Connection = readonly [from: number, to: number];

export default function Topology({ nodes, connections, active, choose, unavailable, label, fallback, drawConnections = true, hardwareAcceleration }: {
  nodes: { id: string; label: string; detail: string; title: string; description?: string }[];
  connections: Connection[];
  active: string;
  choose: (id: string) => void;
  unavailable: boolean;
  label: string;
  fallback: string;
  drawConnections?: boolean;
  hardwareAcceleration: boolean;
}) {
  const graph = useRef<HTMLDivElement>(null);
  const descriptionId = useId();
  const surface = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState(false);
  const [availableColumns, setAvailableColumns] = useState(4);
  const columns = Math.max(1, Math.min(availableColumns, nodes.length));
  const rows = Math.max(1, Math.ceil(nodes.length / columns));

  useLayoutEffect(() => {
    const host = graph.current;
    if (!host) return;
    const resize = () => {
      // Reserve label space before placing the next column.
      setAvailableColumns(Math.max(1, Math.min(4, Math.floor(host.clientWidth / 144))));
    };
    const observer = new ResizeObserver(resize);
    observer.observe(host);
    resize();
    return () => observer.disconnect();
  }, []);
  const count = nodes.length;
  const positions = useMemo(() => Array.from({ length: count }, (_, index) => {
    const row = Math.floor(index / columns);
    const rowColumns = Math.min(columns, count - row * columns);
    return { x: (index % columns + 0.5) / rowColumns, y: (row + 0.5) / rows };
  }), [columns, count, rows]);

  useEffect(() => {
    const host = surface.current;
    if (!hardwareAcceleration) {
      setFailed(false);
      return;
    }
    if (!host || failed || !drawConnections) return;
    let renderer: T.WebGLRenderer;
    try {
      renderer = new T.WebGLRenderer({ alpha: true, antialias: true });
    } catch {
      setFailed(true);
      return;
    }

    const canvas = renderer.domElement;
    host.append(canvas);
    const scene = new T.Scene();
    const camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 10);
    camera.position.z = 2;
    const geometry = new T.BufferGeometry().setFromPoints(
      connections.flatMap(([from, to]) => [from, to].map(index => {
        const { x, y } = positions[index];
        return new T.Vector3(x * 2 - 1, 1 - y * 2, 0);
      }))
    );
    const material = new T.LineBasicMaterial();
    scene.add(new T.LineSegments(geometry, material));
    const draw = () => {
      const width = host.clientWidth;
      const height = host.clientHeight;
      if (!width || !height) return;
      material.color.set(getComputedStyle(host).color);
      renderer.setPixelRatio(visualizationDrawingBuffer(width, height, window.devicePixelRatio).pixelRatio);
      renderer.setSize(width, height, false);
      renderer.render(scene, camera);
    };
    const theme = window.matchMedia("(prefers-color-scheme: dark)");
    theme.addEventListener("change", draw);
    const observer = new ResizeObserver(draw);
    observer.observe(host);
    const lost = () => setFailed(true);
    canvas.addEventListener("webglcontextlost", lost);
    draw();
    return () => {
      observer.disconnect();
      theme.removeEventListener("change", draw);
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.remove();
      geometry.dispose();
      material.dispose();
      renderer.dispose();
      if (!renderer.getContext().isContextLost()) renderer.forceContextLoss();
    };
  }, [connections, drawConnections, failed, hardwareAcceleration, positions]);

  return <>
    <div className={drawConnections ? "topology" : "topology topology-summary"} ref={graph}
      style={drawConnections ? { minHeight: rows * 64 + 4 } : { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
      role="group" aria-label={label}>
      {drawConnections && (hardwareAcceleration && !failed
        ? <div className="topology-lines" aria-hidden="true" ref={surface} />
        : <svg className="topology-lines topology-lines-software" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" focusable="false">
          {connections.map(([from, to]) => <line key={`${from}:${to}`} x1={positions[from].x * 100} y1={positions[from].y * 100}
            x2={positions[to].x * 100} y2={positions[to].y * 100} vectorEffect="non-scaling-stroke" />)}
        </svg>)}
      {nodes.map((node, index) => {
        const { x, y } = positions[index];
        return <button className="topology-node" type="button" key={node.id}
          title={node.title} aria-pressed={node.id === active} aria-disabled={unavailable}
          aria-label={node.description ? `${node.label} ${node.detail}` : undefined}
          aria-describedby={node.description ? `${descriptionId}-${index}` : undefined}
          style={drawConnections ? { left: `${x * 100}%`, top: `${y * 100}%`, width: `calc(${100 / columns}% - 12px)` } : undefined}
          onClick={() => { if (!unavailable) choose(node.id); }}>
          <strong><bdi>{node.label}</bdi></strong>
          <span><bdi>{node.detail}</bdi></span>
          {node.description && <span id={`${descriptionId}-${index}`}>{node.description}</span>}
        </button>;
      })}
    </div>
    {drawConnections && hardwareAcceleration && failed && <p className="topology-note" role="status">{fallback}</p>}
  </>;
}
