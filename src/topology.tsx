import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import * as T from "three";

export type Connection = readonly [from: number, to: number];

export default function Topology({ nodes, connections, active, choose, unavailable, label, fallback, drawConnections = true }: {
  nodes: { id: string; label: string; detail: string; title: string }[];
  connections: Connection[];
  active: string;
  choose: (id: string) => void;
  unavailable: boolean;
  label: string;
  fallback: string;
  drawConnections?: boolean;
}) {
  const graph = useRef<HTMLDivElement>(null);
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
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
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
      material.color.set(getComputedStyle(host).getPropertyValue("--accent").trim());
      renderer.setSize(width, height, false);
      renderer.render(scene, camera);
    };
    const observer = new ResizeObserver(draw);
    observer.observe(host);
    const lost = () => setFailed(true);
    canvas.addEventListener("webglcontextlost", lost);
    draw();
    return () => {
      observer.disconnect();
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.remove();
      geometry.dispose();
      material.dispose();
      renderer.dispose();
    };
  }, [connections, drawConnections, failed, positions]);

  return <>
    <div className="topology" ref={graph} style={{ minHeight: rows * 64 + 4 }} role="group" aria-label={label}>
      {drawConnections && !failed && <div className="topology-lines" aria-hidden="true" ref={surface} />}
      {nodes.map((node, index) => {
        const { x, y } = positions[index];
        return <button className="topology-node" type="button" key={node.id}
          title={node.title} aria-pressed={node.id === active} aria-disabled={unavailable}
          style={{ left: `${x * 100}%`, top: `${y * 100}%`, width: `calc(${100 / columns}% - 12px)` }}
          onClick={() => { if (!unavailable) choose(node.id); }}>
          <strong><bdi>{node.label}</bdi></strong>
          <span><bdi>{node.detail}</bdi></span>
        </button>;
      })}
    </div>
    {drawConnections && failed && <p className="topology-note" role="status">{fallback}</p>}
  </>;
}
