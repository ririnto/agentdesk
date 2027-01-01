import { visualizationDrawingBuffer } from "@schema-stage/web";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import * as T from "three";
import type { Acceleration } from "./host";
import { districtScene } from "./districts";

export type Connection = readonly [from: number, to: number];

function linkScene(connections: Connection[], positions: {x: number; y: number}[]) {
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
  return {
    scene, camera,
    layout(host: HTMLElement) { material.color.set(getComputedStyle(host).color); },
    dispose() { geometry.dispose(); material.dispose(); },
  };
}

export default function Topology({ nodes, connections, active, choose, unavailable, label, legend, fallback, mode, hardwareAcceleration }: {
  nodes: { id: string; label: string; detail: string; title: string; description: string; changed?: number; changes?: boolean[] }[];
  connections: Connection[];
  active: string;
  choose: (id: string) => void;
  unavailable: boolean;
  label: string;
  legend: string;
  fallback: string;
  mode: "graph" | "list" | "districts";
  hardwareAcceleration: Acceleration;
}) {
  const graph = useRef<HTMLDivElement>(null);
  const descriptionId = useId();
  const surface = useRef<HTMLDivElement>(null);
  const [renderer, setRenderer] = useState<T.WebGLRenderer>();
  const [failed, setFailed] = useState(false);
  const drawConnections = mode === "graph";
  const accelerated = mode !== "list" && hardwareAcceleration !== "off" && !failed;
  const spatial = mode === "districts" && accelerated;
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
    if (!host || !accelerated) return;
    let device: T.WebGLRenderer;
    try {
      device = new T.WebGLRenderer({
        alpha: true, antialias: true,
        powerPreference: hardwareAcceleration === "on" ? "high-performance" : "default",
      });
    } catch {
      setFailed(true);
      return;
    }

    const canvas = device.domElement;
    host.append(canvas);
    const lost = () => setFailed(true);
    canvas.addEventListener("webglcontextlost", lost);
    setRenderer(device);
    return () => {
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.remove();
      device.dispose();
      if (!device.getContext().isContextLost()) device.forceContextLoss();
      setRenderer(undefined);
    };
  }, [accelerated, hardwareAcceleration]);

  useEffect(() => {
    const host = surface.current;
    if (!host || !renderer) return;
    const layer = spatial ? districtScene(nodes.flatMap(node => node.changes ? [node.changes] : [])) : linkScene(connections, positions);
    const slots = Array.from(graph.current!.querySelectorAll<HTMLElement>(".district-plot"));
    const draw = () => {
      const width = host.clientWidth;
      const height = host.clientHeight;
      if (!width || !height) return;
      layer.layout(host, slots);
      renderer.setPixelRatio(visualizationDrawingBuffer(width, height, window.devicePixelRatio).pixelRatio);
      renderer.setSize(width, height, false);
      renderer.render(layer.scene, layer.camera);
    };
    const theme = window.matchMedia("(prefers-color-scheme: dark)");
    theme.addEventListener("change", draw);
    const observer = new ResizeObserver(draw);
    observer.observe(host);
    slots.forEach(slot => observer.observe(slot));
    draw();
    return () => {
      observer.disconnect();
      theme.removeEventListener("change", draw);
      layer.dispose();
    };
  }, [renderer, connections, nodes, positions, spatial]);

  return <>
    {(drawConnections || spatial) && <div className="topology-legend topology-note">
      {connections.length > 0 && <span>{legend}</span>}
      <span>{accelerated ? renderer && "WebGL 2" : "SVG"}</span>
    </div>}
    <div className={drawConnections ? "topology" : spatial ? "topology topology-summary districts" : "topology topology-summary"} ref={graph}
      style={drawConnections ? { minHeight: rows * 64 + 4 } : { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
      role="group" aria-label={label}>
      {accelerated && <div className="topology-lines" aria-hidden="true" ref={surface} />}
      {drawConnections && !accelerated && <svg className="topology-lines topology-lines-software" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" focusable="false">
          {connections.map(([from, to]) => <line key={`${from}:${to}`} x1={positions[from].x * 100} y1={positions[from].y * 100}
            x2={positions[to].x * 100} y2={positions[to].y * 100} vectorEffect="non-scaling-stroke" />)}
        </svg>}
      {nodes.map((node, index) => {
        const { x, y } = positions[index];
        return <button className="topology-node" type="button" key={node.id}
          title={`${node.title}\n${node.description}`} aria-pressed={node.id === active} aria-disabled={unavailable}
          aria-label={`${node.label} ${node.detail}`} aria-describedby={`${descriptionId}-${index}`}
          style={drawConnections ? { left: `${x * 100}%`, top: `${y * 100}%`, width: `calc(${100 / columns}% - 12px)` } : undefined}
          onClick={() => { if (!unavailable) choose(node.id); }}>
          {spatial && <span aria-hidden="true" className="district-plot" />}
          <strong><bdi>{node.label}</bdi></strong>
          {node.changed !== undefined && <span className="map-state" aria-hidden="true">
            <span className="lane-pin" data-changed={node.changed > 0} />{node.changed || null}
          </span>}
          <span><bdi>{node.detail}</bdi></span>
          <span id={`${descriptionId}-${index}`} hidden={drawConnections}>{node.description}</span>
        </button>;
      })}
    </div>
    {mode !== "list" && failed && <p className="topology-note" role="status">{fallback}</p>}
  </>;
}
