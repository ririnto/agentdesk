import { useEffect, useRef, useState } from "react";
import type { Workspace } from "./host";
import * as T from "three";

export default function Topology({ workspaces, active, choose, fallback, summary }: {
  workspaces: Workspace[];
  active: string;
  choose: (root: string) => void;
  fallback: string;
  summary: string;
}) {
  const box = useRef<HTMLDivElement>(null);
  const chooseRef = useRef(choose);
  chooseRef.current = choose;
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const host = box.current;
    if (!host) return;
    let renderer: T.WebGLRenderer;
    try {
      renderer = new T.WebGLRenderer({ alpha: true, antialias: true });
    } catch {
      setFailed(true);
      return;
    }
    const canvas = renderer.domElement;
    canvas.setAttribute("aria-hidden", "true");
    host.append(canvas);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    const scene = new T.Scene();
    const camera = new T.OrthographicCamera(-1, 1, 0.7, -0.7, 0.1, 10);
    camera.position.z = 2;
    const geometry = new T.CircleGeometry(0.065, 24);
    const names = workspaces.slice(0, 8);
    const materials = names.map(({ root }) => new T.MeshBasicMaterial({
      color: root === active ? 0x31bdac : 0x8396ca
    }));
    const nodes = materials.map((material, index) => {
      const node = new T.Mesh(geometry, material);
      const angle = index * Math.PI * 2 / Math.max(names.length, 1);
      node.position.set(Math.cos(angle) * 0.54, Math.sin(angle) * 0.46, 0);
      scene.add(node);
      return node;
    });
    const draw = () => {
      const width = host.clientWidth;
      if (!width) return;
      const height = host.clientHeight;
      camera.left = -0.7 * width / height;
      camera.right = -camera.left;
      camera.updateProjectionMatrix();
      renderer.setSize(width, height, false);
      renderer.render(scene, camera);
    };
    const observer = new ResizeObserver(draw);
    observer.observe(host);
    const click = (event: PointerEvent) => {
      const rectangle = canvas.getBoundingClientRect();
      const pointer = new T.Vector2(
        2 * (event.clientX - rectangle.left) / rectangle.width - 1,
        1 - 2 * (event.clientY - rectangle.top) / rectangle.height,
      );
      const ray = new T.Raycaster();
      ray.setFromCamera(pointer, camera);
      const hit = ray.intersectObjects(nodes)[0];
      if (hit) chooseRef.current(names[nodes.findIndex(node => node === hit.object)].root);
    };
    const lost = () => setFailed(true);
    canvas.addEventListener("pointerup", click);
    canvas.addEventListener("webglcontextlost", lost);
    draw();
    return () => {
      observer.disconnect();
      canvas.removeEventListener("pointerup", click);
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.remove();
      geometry.dispose();
      materials.forEach(material => material.dispose());
      renderer.dispose();
    };
  }, [workspaces, active, failed]);

  if (failed) return <p role="status">{fallback}</p>;
  return <><div className="topology" ref={box} />{workspaces.length > 8 && <p>{summary}</p>}</>;
}
