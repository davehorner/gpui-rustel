// Capture the browser's original GPU error before an invalid pipeline cascades
// into invalid render passes and command buffers. No shader or limits are changed.
const installations = new WeakMap();
export function installGpuErrorDiagnostics(onError, record) {
  if (!globalThis.GPUAdapter || !globalThis.GPUDevice) return;
  const prototype = GPUAdapter.prototype;
  const existing = installations.get(prototype);
  if (existing) { existing.onError = onError; existing.record = record; return; }
  const state = {onError, record, devices: new WeakMap(), serial: 0};
  installations.set(prototype, state);
  const request = prototype.requestDevice;
  prototype.requestDevice = async function(...args) {
    const device = await request.apply(this, args);
    const context = {id: ++state.serial, label: args[0]?.label || '', recent: []};
    state.devices.set(device, context);
    device.addEventListener('uncapturederror', event => {
      const error = event.error, type = error?.constructor?.name || 'GPUError';
      const message = error?.message || String(error);
      const recent = context.recent;
      state.onError(`WebGPU ${type}: ${message}`, {
        type, message, deviceId: context.id, deviceLabel: context.label,
        recentPipelines: recent.map(p => p.summary),
      });
      if (context.reported) return;
      context.reported = true;
      // Compilation messages supplement the first error; they must not replace it.
      const modules = new Map();
      for (const pipeline of recent) for (const [stage, module] of pipeline.modules) {
        if (!modules.has(module)) modules.set(module, {pipeline: pipeline.summary.label, stage});
      }
      for (const [module, origin] of modules) {
        if (!module?.getCompilationInfo) continue;
        Promise.resolve().then(() => module.getCompilationInfo()).then(info => {
          const messages = Array.from(info.messages || []).filter(m => m.type === 'error')
            .map(m => ({type: m.type, message: m.message, lineNum: m.lineNum, linePos: m.linePos}));
          if (messages.length) state.record({gpuShaderCompilation: {...origin, messages}});
        }).catch(error => state.record({gpuDiagnosticError: String(error)}));
      }
    }, {capture: true});
    return device;
  };
  const create = GPUDevice.prototype.createRenderPipeline;
  GPUDevice.prototype.createRenderPipeline = function(descriptor) {
    const context = state.devices.get(this);
    if (context) {
      const summary = {
        label: descriptor.label || '(unlabelled)',
        vertex: descriptor.vertex?.entryPoint, fragment: descriptor.fragment?.entryPoint,
        targets: Array.from(descriptor.fragment?.targets || [], t => t?.format || null),
        depthFormat: descriptor.depthStencil?.format,
        sampleCount: descriptor.multisample?.count || 1,
        topology: descriptor.primitive?.topology || 'triangle-list',
      };
      const modules = [['vertex', descriptor.vertex?.module]];
      if (descriptor.fragment) modules.push(['fragment', descriptor.fragment.module]);
      context.recent.push({summary, modules});
      if (context.recent.length > 8) context.recent.shift();
    }
    return create.call(this, descriptor);
  };
}
