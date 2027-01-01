// Imported only by the disposable background measurement build, before the app.
const report = document.createElement('output');
report.style.position = 'fixed';
report.style.clipPath = 'inset(100%)';
document.body.append(report);
const evidence = { requests: 0, renderer: null, lineVertices: 0 };
const publish = () => { report.textContent = `Canvas evidence: ${JSON.stringify(evidence)}`; };
publish();
for (const surface of [HTMLCanvasElement, globalThis.OffscreenCanvas]) {
  if (!surface) continue;
  const getContext = surface.prototype.getContext;
  surface.prototype.getContext = function (kind, ...args) {
    if (!/webgl/i.test(kind)) return getContext.call(this, kind, ...args);
    evidence.requests++;
    publish();
    const gl = getContext.call(this, kind, ...args);
    if (gl) {
      const info = gl.getExtension('WEBGL_debug_renderer_info');
      evidence.renderer = gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
      publish();
    }
    return gl;
  };
}
if (globalThis.WebGL2RenderingContext) {
  const prototype = WebGL2RenderingContext.prototype;
  const draw = prototype.drawArrays;
  prototype.drawArrays = function (mode, first, count) {
    draw.call(this, mode, first, count);
    if (mode === this.LINES && count > 0 && !evidence.lineVertices && !this.isContextLost()) {
      evidence.lineVertices = count;
      publish();
    }
  };
}
