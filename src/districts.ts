import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";

const palette = [0x387aff, 0x10ad8b, 0x9373eb, 0x279bcc];

export function districtScene(plots: boolean[][]) {
  const scene = new T.Scene();
  const geometry = new RoundedBoxGeometry(1, 1, 1, 2, .06);
  const paint = new T.MeshStandardMaterial({ roughness: .42 });
  const count = plots.reduce((total, changes) => total + 2 + changes.length * 2, 0);
  const blocks = new T.InstancedMesh(geometry, paint, count);
  const light = new T.DirectionalLight(0xffffff, 3);
  light.position.set(4, 7, 2);
  const edge = new T.DirectionalLight(0xd8efff, 1.8);
  edge.position.set(-4, 1, 3);
  scene.add(blocks, light, edge, new T.HemisphereLight(0xf7fbff, 0x8895b3, 2.5));
  const camera = new T.OrthographicCamera(0, 1, 1, 0, .1, 800);
  camera.position.z = 400;
  const pose = new T.Object3D();
  pose.rotation.set(Math.PI / 6, -Math.PI / 4, 0);
  const block = new T.Object3D();
  const transform = new T.Matrix4();

  function layout(host: HTMLElement, slots: HTMLElement[]) {
    const bounds = host.getBoundingClientRect();
    camera.right = bounds.width;
    camera.top = bounds.height;
    camera.updateProjectionMatrix();
    let index = 0;
    function box(x: number, y: number, z: number, width: number, height: number, color: T.Color) {
      block.position.set(x, y, z);
      block.scale.set(width, height, width);
      block.updateMatrix();
      blocks.setMatrixAt(index, transform.multiplyMatrices(pose.matrix, block.matrix));
      blocks.setColorAt(index++, color);
    }
    slots.forEach((slot, i) => {
      const rect = slot.getBoundingClientRect();
      const changes = plots[i];
      const scale = Math.min(rect.width / 1.6, rect.height / 1.25);
      pose.scale.setScalar(scale);
      pose.position.set(rect.left - bounds.left + rect.width / 2, bounds.bottom - rect.bottom + rect.height * .39, 0);
      pose.updateMatrix();
      const tint = new T.Color(palette[i % palette.length]);
      box(0, -.06, 0, 1, .09, tint.clone().multiplyScalar(.7));
      box(0, 0, 0, .96, .05, tint.clone().lerp(new T.Color(0xffffff), .2));
      const columns = Math.ceil(Math.sqrt(changes.length));
      const rows = Math.ceil(changes.length / columns);
      const pitch = .8 / columns;
      changes.forEach((changed, j) => {
        const row = Math.floor(j / columns);
        const across = Math.min(columns, changes.length - row * columns);
        const x = (j % columns - (across - 1) / 2) * pitch;
        const z = (row - (rows - 1) / 2) * pitch;
        const color = changed ? new T.Color(0xff9d00) : tint;
        const size = Math.min(.35, pitch * .72);
        const height = size * (changed ? 1.25 : .85);
        box(x, .025 + height / 2, z, size, height, color);
        box(x, .027 + height, z, size * .92, .01, color.clone().lerp(new T.Color(0xffffff), .08));
      });
    });
    blocks.instanceMatrix.needsUpdate = true;
    if (blocks.instanceColor) blocks.instanceColor.needsUpdate = true;
    blocks.computeBoundingSphere();
  }
  return { scene, camera, layout, dispose() { blocks.dispose(); geometry.dispose(); paint.dispose(); } };
}
