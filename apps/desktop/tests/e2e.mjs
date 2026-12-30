// 桌面应用端到端自测（可选，开发用）
//
// v0.6：一页工作台 —— 首帧自动高清化 → 拖时间轴选帧 → 滑块对比 → 换模型/倍率自动重算
//       → 单帧放大预览（滚轮缩放/平移、放大镜、大图模式）→ 整段处理 → 结果对比播放器；
//       外加 720p 超采样与 4:3 画幅回归。
// 做法：启动真实的 DxVideo.exe（带一个命令行视频），打开 WebView2 远程调试端口，
// 用 CDP 驱动界面点击并断言界面状态、生成的文件。跑一遍约几分钟。
//
// 用法：node apps/desktop/tests/e2e.mjs
// 可用环境变量：
//   DXVIDEO_E2E_APP          桌面 exe 路径（默认 apps/desktop/target/release/DxVideo.exe）
//   DXVIDEO_E2E_DIR          测试工作目录（默认 <系统临时目录>/dxvideo-e2e）
//   DXVIDEO_E2E_MODELS_SRC   模型来源目录（默认 docs/poc/cache；也可以指 %LOCALAPPDATA%\DxVideo\models）
//   DXVIDEO_E2E_RUNTIME_SRC  运行库目录（默认 docs/poc/cache/ort-runtime；或 %LOCALAPPDATA%\DxVideo\runtime）
//   FFMPEG / FFPROBE         被测应用用的 ffmpeg / ffprobe（默认 docs/poc/cache/ffmpeg/bin 的完整缓存，其次 PATH；
//                            可指向 vendor/ffmpeg/bin 的精简版验证内置 FFmpeg）
//   DXVIDEO_E2E_GEN_FFMPEG   生成测试输入视频用的 ffmpeg（默认完整缓存；精简版没有 testsrc2/sine 滤镜）
//   DXVIDEO_E2E_WV2_ARGS     附加的 WebView2 浏览器参数（默认 --no-sandbox，见下方说明）
//   DXVIDEO_E2E_BUNDLED      设为 1 时模拟“绿色版”：不往数据目录拷模型/运行库，验证应用能从 exe 同目录找到它们
import { spawn, execFileSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import fs from 'node:fs';
import os from 'node:os';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../../..');
const E = process.env.DXVIDEO_E2E_DIR || path.join(os.tmpdir(), 'dxvideo-e2e');
const APP = process.env.DXVIDEO_E2E_APP || path.join(ROOT, 'apps/desktop/target/release/DxVideo.exe');
const FFMPEG_CACHE = path.join(ROOT, 'docs/poc/cache/ffmpeg/bin');
const FFMPEG = process.env.FFMPEG || (fs.existsSync(path.join(FFMPEG_CACHE, 'ffmpeg.exe'))
  ? path.join(FFMPEG_CACHE, 'ffmpeg.exe') : 'ffmpeg');
const FFPROBE = process.env.FFPROBE || (fs.existsSync(path.join(FFMPEG_CACHE, 'ffprobe.exe'))
  ? path.join(FFMPEG_CACHE, 'ffprobe.exe') : 'ffprobe');
// 生成测试输入视频用（需要 testsrc2 / sine 等滤镜与 libx264/aac；精简内置版没有这些，所以默认仍用完整缓存）
const GEN_FFMPEG = process.env.DXVIDEO_E2E_GEN_FFMPEG || (fs.existsSync(path.join(FFMPEG_CACHE, 'ffmpeg.exe'))
  ? path.join(FFMPEG_CACHE, 'ffmpeg.exe') : FFMPEG);
const MODELS_SRC = process.env.DXVIDEO_E2E_MODELS_SRC || path.join(ROOT, 'docs/poc/cache');
const RUNTIME_SRC = process.env.DXVIDEO_E2E_RUNTIME_SRC || path.join(ROOT, 'docs/poc/cache/ort-runtime');
const PORT = Number(process.env.DXVIDEO_E2E_PORT || 9224);
/*
 * 说明：Chromium 渲染进程的沙箱在受限的自动化环境里可能起不来（界面会一片空白），
 * 所以测试里的 WebView2 默认带 --no-sandbox；正常双击启动不需要它。
 */
const WV2_ARGS = process.env.DXVIDEO_E2E_WV2_ARGS || '--no-sandbox';
const BUNDLED = process.env.DXVIDEO_E2E_BUNDLED === '1';

const VIDEO = path.join(E, 'tiny.mp4');           // 160×90 · 16fps · 8 帧 · 0.5 秒
const VIDEO720 = path.join(E, 'tiny720.mp4');     // 1280×720 · 8fps · 4 帧
const VIDEO43 = path.join(E, 'tiny43.mp4');       // 320×240 · 8fps · 4 帧（4:3 画幅）
const OUT_SMOOTH = path.join(E, 'tiny_smooth.mp4');
const OUT_CLEAR = path.join(E, 'tiny_clear.mp4');
const OUT_ENHANCED = path.join(E, 'tiny_enhanced.mp4');
const OUT_720 = path.join(E, 'tiny720_clear.mp4');
const OUT_43 = path.join(E, 'tiny43_clear.mp4');
const SHOTS = path.join(E, 'shots');
const taskCount = () => {
  try {
    const store = JSON.parse(fs.readFileSync(path.join(E, 'data/tasks.json'), 'utf8'));
    return (store.tasks || []).length;
  } catch (_) {
    return 0;
  }
};

let passed = 0;
let failed = 0;
function ok(cond, name, extra = '') {
  if (cond) { passed++; console.log('PASS', name); }
  else { failed++; console.log('FAIL', name, extra); }
}

function prepare() {
  fs.mkdirSync(path.join(E, 'data/models/rife'), { recursive: true });
  fs.mkdirSync(path.join(E, 'data/runtime'), { recursive: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  try { fs.unlinkSync(path.join(E, 'data/tasks.json')); } catch (_) {}
  try { fs.rmSync(path.join(E, 'data/preview'), { recursive: true, force: true }); } catch (_) {}
  for (const base of [OUT_SMOOTH, OUT_CLEAR, OUT_ENHANCED, OUT_720, OUT_43]) {
    try { fs.unlinkSync(base); } catch (_) {}
    for (let i = 1; i <= 3; i++) {
      try { fs.unlinkSync(base.replace(/\.mp4$/, `_${i}.mp4`)); } catch (_) {}
    }
  }

  if (!fs.existsSync(APP)) throw new Error(`找不到桌面 exe：${APP}（先运行 bash scripts/build-desktop.sh）`);
  if (!BUNDLED) for (const [src, dst] of [
    ['nomosuni2x_fp16_u8.onnx', 'data/models/nomosuni2x_fp16_u8.onnx'],
    ['nomosuni2x_fp16_u8_ds2.onnx', 'data/models/nomosuni2x_fp16_u8_ds2.onnx'],
    ['realplksr_webphoto_fp16_u8.onnx', 'data/models/realplksr_webphoto_fp16_u8.onnx'],
    ['animevideov3_512_fp16_u8.onnx', 'data/models/animevideov3_512_fp16_u8.onnx'],
    ['animevideov3_512_fp16_u8_ds2.onnx', 'data/models/animevideov3_512_fp16_u8_ds2.onnx'],
    ['animejanai_sharp2x_fp16_u8.onnx', 'data/models/animejanai_sharp2x_fp16_u8.onnx'],
    ['rife/rife426_fp16w_u8.onnx', 'data/models/rife/rife426_fp16w_u8.onnx'],
  ]) {
    const d = path.join(E, dst);
    if (!fs.existsSync(d)) fs.copyFileSync(path.join(MODELS_SRC, src), d);
  }
  if (!BUNDLED) {
    // DirectML.dll 用系统自带的（Windows 10 1903+ 的 C:\Windows\System32），不再随包分发
    for (const dll of ['onnxruntime.dll']) {
      const d = path.join(E, 'data/runtime', dll);
      if (!fs.existsSync(d)) fs.copyFileSync(path.join(RUNTIME_SRC, dll), d);
    }
    const worker = path.join(path.dirname(APP), 'dxvideo-worker.exe');
    if (!fs.existsSync(worker)) {
      fs.copyFileSync(path.join(ROOT, 'target/release/dxvideo-worker.exe'), worker);
    }
  }
  if (!fs.existsSync(VIDEO)) {
    execFileSync(GEN_FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=160x90:rate=16:duration=0.5',
      '-f', 'lavfi', '-i', 'sine=frequency=440:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest', VIDEO]);
  }
  if (!fs.existsSync(VIDEO720)) {
    // 720p 源：4× 模型会得到 5120×2880（超过 H.264 硬件编码上限 4096），用于超采样测试
    execFileSync(GEN_FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=1280x720:rate=8:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', VIDEO720]);
  }
  if (!fs.existsSync(VIDEO43)) {
    execFileSync(GEN_FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=320x240:rate=8:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', VIDEO43]);
  }
}

let ws;
let nextId = 1;
const pending = new Map();
const consoleMsgs = [];

function send(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
}

async function ev(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) {
    throw new Error('eval failed: ' + JSON.stringify(r.exceptionDetails.exception?.description || r.exceptionDetails));
  }
  return r.result.value;
}

async function waitFor(expr, timeoutMs = 20000, label = expr) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const v = await ev(expr).catch(() => null);
    if (v) return v;
    await sleep(150);
  }
  throw new Error('timeout waiting for: ' + label);
}

const VIEW_IS = (v) => `(() => {
  if (!document.querySelector('.screen.workspace.is-active')) return false;
  const w = document.querySelector('#viewer');
  if (!w || w.dataset.view !== '${v}') return false;
  if ('${v}' === 'frame') return !document.querySelector('#framePane').hidden;
  if ('${v}' === 'proc') return !document.querySelector('#procPane').hidden;
  return !document.querySelector('#resultPane').hidden;
})()`;

const FRAME_READY = `(() => {
  if (!document.querySelector('.screen.workspace.is-active')) return false;
  if (document.querySelector('#viewer').dataset.view !== 'frame') return false;
  const box = document.querySelector('#frameBox');
  const a = document.querySelector('#frameAfter');
  const b = document.querySelector('#frameBefore');
  const chip = document.querySelector('#enhanceChip');
  return box.classList.contains('is-compare')
    && document.querySelector('#frameLoading').classList.contains('is-hidden')
    && !chip.classList.contains('is-busy')
    && b.complete && b.naturalWidth > 0 && a.complete && a.naturalWidth > 0;
})()`;

const FRAME_PLAIN = (w, h) => `(() => {
  if (!document.querySelector('.screen.workspace.is-active')) return false;
  if (document.querySelector('#viewer').dataset.view !== 'frame') return false;
  const box = document.querySelector('#frameBox');
  if (box.classList.contains('is-compare')) return false;
  if (!document.querySelector('#frameLoading').classList.contains('is-hidden')) return false;
  const chip = document.querySelector('#enhanceChip');
  if (chip.classList.contains('is-busy')) return false;
  const b = document.querySelector('#frameBefore');
  const a = document.querySelector('#frameAfter');
  const src = b.getAttribute('src') || '';
  return chip.textContent === '原片 ${w}×${h}' && a.hidden
    && b.complete && b.naturalWidth === ${w} && b.naturalHeight === ${h}
    && /[?&]v=\\d+/.test(src);
})()`;

const READY_VIDEO = `(() => {
  if (!document.querySelector('.screen.workspace.is-active')) return false;
  if (document.querySelector('#viewer').dataset.view !== 'result') return false;
  const c = document.querySelector('#compare');
  const v = document.querySelector('#cmpAfterVideo');
  const b = document.querySelector('#cmpBeforeVideo');
  return !c.classList.contains('is-frames') && v.readyState >= 2 && b.readyState >= 2
    && !document.querySelector('#cmpBar').hidden
    && document.querySelector('#compareLoading').classList.contains('is-hidden');
})()`;

async function shot(name) {
  const r = await send('Page.captureScreenshot', { format: 'png' });
  fs.writeFileSync(path.join(SHOTS, `${name}.png`), Buffer.from(r.data, 'base64'));
}

const frameSeq = () => ev(`(() => {
  const a = document.querySelector('#frameAfter');
  const src = a ? (a.getAttribute('src') || '') : '';
  return Number(src.split('v=')[1]) || 0;
})()`);

async function waitFrameSize(w, h, timeoutMs = 60000, afterSeq = 0) {
  await waitFor(`(() => {
    if (!document.querySelector('.screen.workspace.is-active')) return false;
    if (document.querySelector('#viewer').dataset.view !== 'frame') return false;
    if (!document.querySelector('#frameBox').classList.contains('is-compare')) return false;
    if (!document.querySelector('#frameLoading').classList.contains('is-hidden')) return false;
    if (document.querySelector('#enhanceChip').classList.contains('is-busy')) return false;
    const a = document.querySelector('#frameAfter');
    const b = document.querySelector('#frameBefore');
    const src = a.getAttribute('src') || '';
    const seq = Number(src.split('v=')[1]) || 0;
    return seq > ${afterSeq} && b.complete && b.naturalWidth > 0
      && a.complete && a.naturalWidth === ${w} && a.naturalHeight === ${h};
  })()`, timeoutMs, `frame ${w}x${h} (seq > ${afterSeq})`);
  return ev(`document.querySelector('#enhanceChip').textContent`);
}

const selectModel = async (sel, value) => {
  await ev(`(() => {
    const s = document.querySelector('${sel}');
    s.value = ${JSON.stringify(value)};
    s.dispatchEvent(new Event('change', { bubbles: true }));
  })()`);
};

const selectOutScale = async (value) => {
  await ev(`(() => {
    const s = document.querySelector('#outScaleSelect');
    s.value = ${JSON.stringify(value)};
    s.dispatchEvent(new Event('change', { bubbles: true }));
  })()`);
};

const selectFrame = async (idx) => {
  await ev(`(() => {
    const s = document.querySelector('#scrubSeek');
    s.value = '${idx}';
    s.dispatchEvent(new Event('input', { bubbles: true }));
    s.dispatchEvent(new Event('change', { bubbles: true }));
  })()`);
};

const dropFile = async (file) => {
  const p = file.replace(/\\/g, '/');
  await ev(`window.__TAURI__.event.emit('tauri://drag-drop', { type: 'drop', paths: [${JSON.stringify(p)}], position: { x: 10, y: 10 } })`);
};

const probeOut = (file) => execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
  '-show_entries', 'stream=width,height,r_frame_rate,nb_frames', '-of', 'csv=p=0', file]).toString().trim();

async function main() {
  prepare();
  const env = {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `${WV2_ARGS} --remote-debugging-port=${PORT} --remote-allow-origins=*`,
    WEBVIEW2_USER_DATA_FOLDER: path.join(E, 'wv2-e2e'),
    'DXVIDEO_DATA_DIR': path.join(E, 'data'),
  };
  if (!BUNDLED) {
    env['DXVIDEO_MODELS_DIR'] = path.join(E, 'data/models');
    env['DXVIDEO_ORT_DLL'] = path.join(E, 'data/runtime/onnxruntime.dll');
    env['DXVIDEO_FFMPEG'] = FFMPEG;
    env['DXVIDEO_FFPROBE'] = FFPROBE;
  } else {
    // 确保不走环境变量覆盖，强制应用按 exe 同目录去找模型/运行库/worker
    delete env['DXVIDEO_MODELS_DIR'];
    delete env['DXVIDEO_ORT_DLL'];
    delete env['DXVIDEO_WORKER'];
    delete env['DXVIDEO_FFMPEG'];
    delete env['DXVIDEO_FFPROBE'];
  }
  const app = spawn(APP, [VIDEO], { env, stdio: 'ignore' });
  const cleanup = () => {
    try { ws && ws.close(); } catch (_) {}
    try { app.kill(); } catch (_) {}
    try {
      if (process.platform === 'win32') execFileSync('taskkill', ['/F', '/PID', String(app.pid)], { stdio: 'ignore' });
    } catch (_) {}
    try {
      if (process.platform === 'win32') execFileSync('taskkill', ['/F', '/IM', 'DxVideo.exe'], { stdio: 'ignore' });
    } catch (_) {}
  };

  try {
    let target;
    for (let i = 0; i < 80; i++) {
      try {
        const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
        target = list.find((t) => t.type === 'page');
        if (target && target.webSocketDebuggerUrl) break;
      } catch (_) { /* retry */ }
      await sleep(250);
    }
    if (!target) throw new Error('no webview target');

    ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
    ws.onmessage = (e) => {
      const m = JSON.parse(e.data);
      if (m.id && pending.has(m.id)) {
        const { resolve, reject } = pending.get(m.id);
        pending.delete(m.id);
        if (m.error) reject(new Error(JSON.stringify(m.error))); else resolve(m.result);
      } else if (m.method === 'Runtime.consoleAPICalled') {
        consoleMsgs.push(m.params.args.map((a) => a.value ?? a.description ?? '').join(' '));
      } else if (m.method === 'Runtime.exceptionThrown') {
        consoleMsgs.push('EXC ' + (m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text));
      }
    };
    await send('Runtime.enable');
    await send('Page.enable');
    await send('Emulation.setDeviceMetricsOverride', { width: 1080, height: 760, deviceScaleFactor: 1, mobile: false });

    // ---------- A. 启动即载入命令行视频：一页工作台 + 首帧自动高清化 ----------
    await waitFor(`!!(window.__TAURI__ && document.querySelector('.screen.workspace.is-active') && document.querySelector('#fileName').textContent === 'tiny.mp4')`, 15000, 'workspace with tiny.mp4');
    await waitFor(FRAME_READY, 90000, 'first frame enhanced (tiny.mp4)');
    await waitFor(`(() => { const a = document.querySelector('#frameAfter'); return a.complete && a.naturalWidth === 320 && a.naturalHeight === 180; })()`, 30000, 'auto frame 320x180');
    const boot = await ev(`(() => {
      const r = {};
      r.name = document.querySelector('#fileName').textContent;
      r.meta = document.querySelector('#fileMeta').textContent;
      r.thumb = (document.querySelector('#fileThumb').src || '').slice(0, 23);
      r.hw = document.querySelector('#hwInfo span').textContent;
      r.upOpts = [...document.querySelector('#clarityModel').options].map(o => o.value);
      r.ipOpts = [...document.querySelector('#interpModel').options].map(o => o.value);
      r.upLabels = [...document.querySelector('#clarityModel').options].map(o => o.textContent);
      r.ipLabels = [...document.querySelector('#interpModel').options].map(o => o.textContent);
      r.upVal = document.querySelector('#clarityModel').value;
      r.ipVal = document.querySelector('#interpModel').value;
      r.outVal = document.querySelector('#outScaleSelect').value;
      r.outOpts = [...document.querySelector('#outScaleSelect').options].map(o => o.value);
      r.outLabels = [...document.querySelector('#outScaleSelect').options].map(o => o.textContent);
      r.upHint = document.querySelector('#upscaleHint').textContent;
      r.ipHint = document.querySelector('#interpHint').textContent;
      r.outHint = document.querySelector('#outScaleHint').textContent;
      r.outHidden = document.querySelector('#outScaleRow').hidden;
      r.upscaleHidden = document.querySelector('#upscaleRow').hidden;
      r.interpHidden = document.querySelector('#interpRow').hidden;
      r.cards = document.querySelectorAll('.card').length;
      r.hasPreset = !!document.querySelector('#presetSelect') || !!document.querySelector('#savePresetBtn');
      r.presetRow = !!document.querySelector('#presetRow');
      r.recNote = document.querySelector('#recNote').textContent;
      r.recTitle = document.querySelector('#recLine').title;
      r.summary = document.querySelector('#outSummary').textContent;
      r.view = document.querySelector('#viewer').dataset.view;
      r.timelineHidden = document.querySelector('#timeline').hidden;
      r.cmpBarHidden = document.querySelector('#cmpBar').hidden;
      r.procBarHidden = document.querySelector('#procBar').hidden;
      r.resultBarHidden = document.querySelector('#resultBar').hidden;
      r.startText = document.querySelector('#startBtn').textContent;
      r.startDisabled = document.querySelector('#startBtn').disabled;
      r.badge = document.querySelector('#frameBadge').textContent;
      r.scrubTime = document.querySelector('#scrubTime').textContent;
      r.scrub = {
        min: document.querySelector('#scrubSeek').min,
        max: document.querySelector('#scrubSeek').max,
        step: document.querySelector('#scrubSeek').step,
        value: document.querySelector('#scrubSeek').value,
      };
      return r;
    })()`);
    ok(boot.name === 'tiny.mp4', '文件名', boot.name);
    ok(/160×90/.test(boot.meta), '视频信息含 160×90', boot.meta);
    ok(boot.thumb.startsWith('data:image/jpeg'), '缩略图已生成', boot.thumb);
    ok(/显卡编码/.test(boot.hw) && /DirectML/.test(boot.hw), '硬件加速信息', boot.hw);
    ok(boot.upOpts.length === 5 && boot.upOpts[0] === ''
      && ['nomosuni-2x', 'realplksr-webphoto-4x', 'animevideov3-4x', 'animejanai-v3-sharp-2x'].every(id => boot.upOpts.includes(id))
      && !boot.upOpts.includes('auto'),
      '放大模型列表（不放大 + 4 个模型，无自动）', JSON.stringify(boot.upOpts));
    ok(boot.ipOpts.length === 2 && boot.ipOpts[0] === '' && boot.ipOpts[1] === 'rife-4.26', '补帧列表（不补帧 + RIFE 4.26）', JSON.stringify(boot.ipOpts));
    ok(boot.upLabels[0] === '不放大' && boot.ipLabels[0] === '不补帧', '下拉第一项为不放大 / 不补帧', JSON.stringify([boot.upLabels[0], boot.ipLabels[0]]));
    ok(boot.upLabels.some(t => t.includes('NomosUni'))
      && boot.upLabels.some(t => t.includes('RealPLKSR'))
      && boot.upLabels.some(t => t.includes('Real-ESRGAN'))
      && boot.upLabels.some(t => t.includes('AnimeJaNai V3'))
      && boot.ipLabels.some(t => t.includes('补到 60 帧') && t.includes('RIFE 4.26')), '模型选项文案精简并带模型短名', JSON.stringify([boot.upLabels, boot.ipLabels]));
    ok(!boot.upLabels.some(t => /非商用|自动/.test(t)) && !boot.ipLabels.some(t => /非商用|自动/.test(t))
      && !boot.upLabels.some(t => t.includes('AnimeJaNai') && t.includes('非商')), '下拉文案不含「非商用」与「自动」', JSON.stringify(boot.upLabels));
    ok(boot.upVal === 'nomosuni-2x' && boot.ipVal === 'rife-4.26', '按视频信息预选具体模型（不再显示自动）', JSON.stringify({ up: boot.upVal, ip: boot.ipVal }));
    ok(boot.outVal === '2' && boot.outOpts.join(',') === '2,1' && /2× 直出/.test(boot.outLabels[0]) && /1×（保持原分辨率）/.test(boot.outLabels[1]),
      '输出倍率默认模型直出（2×），列出 2× / 1×', JSON.stringify({ val: boot.outVal, opts: boot.outOpts, labels: boot.outLabels }));
    ok(boot.upHint === '模型 2×' && boot.ipHint === '16 帧 → 60 帧' && /输出 320×180/.test(boot.outHint), '三行说明文字', JSON.stringify({ up: boot.upHint, ip: boot.ipHint, out: boot.outHint }));
    ok(boot.cards === 0 && !boot.hasPreset && !boot.presetRow, '已移除处理方式卡片与预设入口', JSON.stringify({ cards: boot.cards, hasPreset: boot.hasPreset, presetRow: boot.presetRow }));
    ok(/按视频信息预选/.test(boot.recNote) && /画面只有 160×90/.test(boot.recTitle), '方案栏显示预选提示与依据', JSON.stringify({ note: boot.recNote, title: boot.recTitle }));
    ok(/320×180/.test(boot.summary) && /60 帧/.test(boot.summary) && /MP4/.test(boot.summary), '输出摘要含 320×180 / 60 帧 / MP4', boot.summary);
    ok(boot.view === 'frame' && !boot.timelineHidden && boot.cmpBarHidden && boot.procBarHidden && boot.resultBarHidden,
      '一页工作台：帧视图与时间轴可见，其它工具条隐藏', JSON.stringify({ view: boot.view, timeline: boot.timelineHidden, cmp: boot.cmpBarHidden, proc: boot.procBarHidden, result: boot.resultBarHidden }));
    ok(boot.startText === '开始处理整段' && !boot.startDisabled, '开始按钮文案与可用状态', JSON.stringify({ text: boot.startText, disabled: boot.startDisabled }));
    ok(/第 2 \/ 8 帧/.test(boot.badge) && /^00:00\.0 \/ 00:00\.5$/.test(boot.scrubTime), '默认停在 10% 处的一帧并显示帧号/时间', JSON.stringify({ badge: boot.badge, time: boot.scrubTime }));
    ok(boot.scrub.min === '0' && boot.scrub.max === '7' && boot.scrub.step === '1' && boot.scrub.value === '1', '时间轴按帧步进（8 帧）', JSON.stringify(boot.scrub));

    const f1 = await ev(`(() => {
      const b = document.querySelector('#frameBefore');
      const a = document.querySelector('#frameAfter');
      const bs = getComputedStyle(b);
      const as = getComputedStyle(a);
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      return {
        beforeW: b.naturalWidth, beforeH: b.naturalHeight,
        afterW: a.naturalWidth, afterH: a.naturalHeight,
        beforeSrc: (b.getAttribute('src') || '').slice(0, 8),
        afterSrc: (a.getAttribute('src') || '').slice(0, 8),
        beforeFilter: bs.filter, afterFilter: as.filter,
        beforeTransform: bs.transform,
        beforeFit: bs.objectFit, afterFit: as.objectFit,
        compare: box.classList.contains('is-compare'),
        dividerHidden: document.querySelector('#frameDivider').hidden,
        handleHidden: document.querySelector('#frameHandle').hidden,
        tagAfterHidden: document.querySelector('#frameTagAfter').hidden,
        chip: document.querySelector('#enhanceChip').textContent,
        pos: box.style.getPropertyValue('--pos'),
        ratio: r.width / r.height,
        loadingHidden: document.querySelector('#frameLoading').classList.contains('is-hidden'),
      };
    })()`);
    ok(f1.beforeW === 160 && f1.beforeH === 90, '原片是原始分辨率 160×90', JSON.stringify(f1));
    ok(f1.afterW === 320 && f1.afterH === 180, '自动模型处理后 320×180', JSON.stringify({ w: f1.afterW, h: f1.afterH }));
    ok(!f1.beforeSrc.startsWith('data:') && !f1.afterSrc.startsWith('data:'), '原片/处理后走本地无损文件（不是 base64 预览）', JSON.stringify({ before: f1.beforeSrc, after: f1.afterSrc }));
    ok(f1.beforeFilter === 'none' && f1.afterFilter === 'none' && f1.beforeTransform === 'none', '原片没有任何滤镜/变换', JSON.stringify({ bf: f1.beforeFilter, af: f1.afterFilter, bt: f1.beforeTransform }));
    ok(f1.beforeFit === 'fill' && f1.afterFit === 'fill', '画面按真实像素铺满舞台（不裁切）', JSON.stringify({ bf: f1.beforeFit, af: f1.afterFit }));
    ok(f1.compare && !f1.dividerHidden && !f1.handleHidden && !f1.tagAfterHidden && f1.pos === '50%',
      '滑块对比默认出现在 50%', JSON.stringify(f1));
    ok(/^320×180 · .+ 秒$/.test(f1.chip), '单帧标签显示输出尺寸与耗时', f1.chip);
    ok(Math.abs(f1.ratio - 16 / 9) < 0.03, '舞台画幅 16:9', String(f1.ratio));
    ok(f1.loadingHidden, '加载遮罩已隐藏', String(f1.loadingHidden));
    await sleep(300);
    await shot('01-workspace');

    // ---------- B. 更多设置 ----------
    await ev(`document.querySelector('#gearBtn').click()`);
    await sleep(350);
    const sheet = await ev(`({
      open: document.querySelector('#sheet').classList.contains('open'),
      aria: document.querySelector('#sheet').getAttribute('aria-hidden'),
      dir: document.querySelector('#outDir').textContent,
      hw: document.querySelector('#hwInfo span').textContent,
      hwInAbout: !!document.querySelector('.about-list #hwInfo'),
      hasNote: !!document.querySelector('.sheet-note'),
      licSummary: document.querySelector('.license-details summary').textContent,
      licOpen: document.querySelector('.license-details').open,
      about: {
        version: document.querySelector('#aboutVersion').textContent,
        author: document.querySelector('#aboutAuthor').textContent,
        repo: document.querySelector('#aboutRepo').textContent,
      },
      hasQuality: !!document.querySelector('#qualitySeg'),
      hasSpeed: !!document.querySelector('#speedSeg'),
      hasModels: !!document.querySelector('#openModelsBtn') || !!document.querySelector('#modelsDir'),
      licenses: document.querySelector('#aboutLicenses').textContent,
    })`);
    ok(sheet.open && sheet.aria === 'false', '设置面板打开', JSON.stringify(sheet));
    ok(/一起|原视频/.test(sheet.dir), '保存位置文案', sheet.dir);
    ok(sheet.hwInAbout && /推理：显卡（DirectML） · 编码：/.test(sheet.hw), '加速信息并入关于区（单行）', sheet.hw);
    ok(/^v\d+\.\d+\.\d+$/.test(sheet.about.version), '关于区显示版本号', sheet.about.version);
    ok(/Pigbigstar/.test(sheet.about.author) && /@pigbigstar/.test(sheet.about.author), '关于区显示作者', sheet.about.author);
    ok(/github\.com\/pigbigstar\/DxVideo/.test(sheet.about.repo), '关于区显示 GitHub 仓库', sheet.about.repo);
    ok(!sheet.hasQuality && !sheet.hasSpeed && !sheet.hasModels, '设置面板已去掉输出质量 / 处理速度 / 模型文件', JSON.stringify(sheet));
    ok(/CC BY-NC-SA 4\.0/.test(sheet.licenses) && /仅限非商业使用/.test(sheet.licenses) && /MIT/.test(sheet.licenses) && /NomosUni|AnimeJaNai|RIFE/.test(sheet.licenses),
      '关于区列出模型许可（含非商业说明）', sheet.licenses);
    ok(!sheet.hasNote && sheet.licSummary === '模型与组件许可' && !sheet.licOpen,
      '设置面板精简：无顶部提示条，模型许可默认折叠', JSON.stringify({ hasNote: sheet.hasNote, licSummary: sheet.licSummary, licOpen: sheet.licOpen }));
    const ctxBlocked = await ev(`(() => { const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }); document.body.dispatchEvent(e); return e.defaultPrevented; })()`);
    ok(ctxBlocked === true, '右键菜单已禁用', String(ctxBlocked));
    const diag = await ev(`window.__TAURI__.core.invoke('diagnostics')`);
    ok(/视频编码：/.test(diag) && /模型：/.test(diag) && /导出格式：MP4/.test(diag), '诊断信息内容', diag);
    ok(/ffmpeg：ffmpeg version n?\d+\.\d+/.test(diag), '诊断信息含 FFmpeg 版本', diag.split('\n').find(l => l.startsWith('ffmpeg：')) || diag);
    ok(!/zxc/i.test(diag), '诊断信息不含用户名', diag);
    await shot('02-sheet');
    await ev(`document.querySelector('#sheetClose').click()`);
    await sleep(250);

    // ---------- C. 不放大只补帧 / 两个都不选 ----------
    await selectModel('#clarityModel', '');
    await waitFor(FRAME_PLAIN(160, 90), 30000, 'plain frame after clearing upscale');
    const c1 = await ev(`({
      upHidden: document.querySelector('#upscaleRow').hidden,
      ipHidden: document.querySelector('#interpRow').hidden,
      outHidden: document.querySelector('#outScaleRow').hidden,
      summary: document.querySelector('#outSummary').textContent,
      tip: document.querySelector('#frameTip').hidden,
      chip: document.querySelector('#enhanceChip').textContent,
      afterHidden: document.querySelector('#frameAfter').hidden,
      timelineHidden: document.querySelector('#timeline').hidden,
      startText: document.querySelector('#startBtn').textContent,
      startDisabled: document.querySelector('#startBtn').disabled,
    })`);
    ok(!c1.upHidden && !c1.ipHidden && c1.outHidden, '不放大时隐藏输出倍率，保留放大/补帧两行', JSON.stringify(c1));
    ok(/160×90/.test(c1.summary) && /60 帧/.test(c1.summary), '只补帧摘要 160×90 / 60 帧', c1.summary);
    ok(c1.tip === false, '只补帧时显示单帧说明', String(c1.tip));
    ok(c1.chip === '原片 160×90' && c1.afterHidden, '只补帧时单帧只显示原片', JSON.stringify({ chip: c1.chip, afterHidden: c1.afterHidden }));
    ok(!c1.timelineHidden && c1.startText === '开始处理整段' && !c1.startDisabled, '仍可拖时间轴，开始按钮可用', JSON.stringify(c1));
    await sleep(200);
    await shot('03-frame-smooth');

    // 两个都不选：开始按钮禁用并提示
    await selectModel('#interpModel', '');
    await waitFor(FRAME_PLAIN(160, 90), 30000, 'plain frame after clearing interp too');
    const cNone = await ev(`({
      summary: document.querySelector('#outSummary').textContent,
      disabled: document.querySelector('#startBtn').disabled,
      title: document.querySelector('#startBtn').title,
      tip: document.querySelector('#frameTip').hidden,
    })`);
    ok(cNone.disabled && /请选择放大模型或补帧方案/.test(cNone.summary) && /请先选择放大模型或补帧方案/.test(cNone.title) && cNone.tip,
      '不放大且不补帧时禁用开始并提示', JSON.stringify(cNone));
    await selectModel('#interpModel', 'rife-4.26');
    await sleep(200);
    ok(await ev(`!document.querySelector('#startBtn').disabled`), '选回补帧后开始按钮恢复可用');
    ok(await ev(`!document.querySelector('#previewBtn')`), '已移除「先看 2 秒」按钮');

    // ---------- D. 预设入口已移除 ----------
    ok(await ev(`!document.querySelector('#presetSelect') && !document.querySelector('#savePresetBtn') && !document.querySelector('#presetRow')`),
      '已移除预设下拉与另存为按钮');

    // ---------- E. 整段补帧：同一页切到处理中 → 结果对比 ----------
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(VIEW_IS('proc'), 8000, 'proc view (smooth)');
    const proc1 = await ev(`({
      stage: document.querySelector('#procStage').textContent,
      barHidden: document.querySelector('#procBar').hidden,
      timelineHidden: document.querySelector('#timeline').hidden,
      cmpHidden: document.querySelector('#cmpBar').hidden,
      resultHidden: document.querySelector('#resultBar').hidden,
      panelDisabled: document.querySelector('#panel').classList.contains('is-disabled'),
      startDisabled: document.querySelector('#startBtn').disabled,
      startText: document.querySelector('#startBtn').textContent,
      changeDisabled: document.querySelector('#changeFileBtn').disabled,
    })`);
    ok(/补帧|准备|保存/.test(proc1.stage), '处理中阶段文案', proc1.stage);
    ok(!proc1.barHidden && proc1.timelineHidden && proc1.cmpHidden && proc1.resultHidden, '处理中在同一页显示进度条', JSON.stringify(proc1));
    ok(proc1.panelDisabled && proc1.startDisabled && proc1.startText === '正在处理…' && proc1.changeDisabled,
      '处理中锁定方案栏与换视频按钮', JSON.stringify(proc1));
    await waitFor(`parseInt(document.querySelector('#procPct').textContent, 10) > 0`, 15000, 'progress > 0');
    await shot('04-processing');
    const preview = await ev(`window.__TAURI__.core.invoke('preview_frame', { path: ${JSON.stringify(VIDEO.replace(/\\/g, '/'))}, time: 0.1, maxWidth: 480 })`);
    ok(/^data:image\/jpeg;base64,/.test(preview), '按时间抽帧可用（处理中画面预览）', preview.slice(0, 30));
    await waitFor(VIEW_IS('result'), 90000, 'result view (smooth)');
    await waitFor(READY_VIDEO, 20000, 'compare player (smooth)');
    await sleep(300);
    const done1 = await ev(`(() => {
      const sub = document.querySelector('#resultSub').textContent;
      return {
        sub,
        loadingHidden: document.querySelector('#compareLoading').classList.contains('is-hidden'),
        framesMode: document.querySelector('#compare').classList.contains('is-frames'),
        barHidden: document.querySelector('#cmpBar').hidden,
        resultHidden: document.querySelector('#resultBar').hidden,
        timelineHidden: document.querySelector('#timeline').hidden,
        frameHidden: document.querySelector('#framePane').hidden,
        time: document.querySelector('#cmpTime').textContent,
        afterDur: document.querySelector('#cmpAfterVideo').duration,
        beforeDur: document.querySelector('#cmpBeforeVideo').duration,
        beforeWrapFilter: getComputedStyle(document.querySelector('.compare-before-wrap')).filter,
        beforeImgFilter: getComputedStyle(document.querySelector('.compare-before')).filter,
        afterWrapFilter: getComputedStyle(document.querySelector('.compare-after-wrap')).filter,
        startEnabled: !document.querySelector('#startBtn').disabled,
        panelDisabled: document.querySelector('#panel').classList.contains('is-disabled'),
        panelTitle: document.querySelector('#resultSub').title,
      };
    })()`);
    ok(/tiny_smooth\.mp4/.test(done1.sub) && /60 帧/.test(done1.sub), '结果信息显示输出文件与帧率', done1.sub);
    ok(/160×90/.test(done1.sub) && /显卡加速/.test(done1.sub), '结果信息标注分辨率与显卡加速', done1.sub);
    ok(done1.loadingHidden && !done1.framesMode && !done1.barHidden, '整段结果可直接播放对比', JSON.stringify(done1));
    ok(!done1.resultHidden && done1.timelineHidden && done1.frameHidden, '同一页切到结果视图', JSON.stringify(done1));
    ok(done1.time === '00:00.0 / 00:00.5' && done1.afterDur > 0 && done1.beforeDur > 0, '对比时间码与时长', JSON.stringify({ time: done1.time, after: done1.afterDur, before: done1.beforeDur }));
    ok(done1.beforeWrapFilter === 'none' && done1.beforeImgFilter === 'none' && done1.afterWrapFilter === 'none',
      '整段对比的原片层没有滤镜', JSON.stringify({ wrap: done1.beforeWrapFilter, img: done1.beforeImgFilter, after: done1.afterWrapFilter }));
    ok(done1.startEnabled && !done1.panelDisabled, '结果出来后方案栏解锁', JSON.stringify({ startEnabled: done1.startEnabled, panelDisabled: done1.panelDisabled }));
    await shot('05-result-smooth');
    ok(fs.existsSync(OUT_SMOOTH), '补帧输出文件存在', OUT_SMOOTH);

    // 播放器：拖动时间轴 / 逐帧 / 播放 / 左右拖动分界线
    const seekRes = await ev(`(() => {
      const s = document.querySelector('#cmpSeek');
      s.value = '500';
      s.dispatchEvent(new Event('input', { bubbles: true }));
      const v = document.querySelector('#cmpAfterVideo');
      const b = document.querySelector('#cmpBeforeVideo');
      return { t: v.currentTime, bt: b.currentTime, dur: v.duration,
               time: document.querySelector('#cmpTime').textContent };
    })()`);
    ok(Math.abs(seekRes.t - seekRes.dur / 2) < 0.08 && Math.abs(seekRes.bt - seekRes.dur / 2) < 0.08,
      '时间轴拖动到任意位置（前后同步）', JSON.stringify(seekRes));

    const stepRes = await ev(`(async () => {
      const v = document.querySelector('#cmpAfterVideo');
      const before = v.currentTime;
      document.querySelector('#cmpPrevBtn').click();
      await new Promise(r => setTimeout(r, 150));
      const prev = v.currentTime;
      document.querySelector('#cmpNextBtn').click();
      await new Promise(r => setTimeout(r, 150));
      return { before, prev, next: v.currentTime, time: document.querySelector('#cmpTime').textContent };
    })()`);
    ok(stepRes.prev < stepRes.before || stepRes.prev === 0, '上一帧按钮可逐帧后退', JSON.stringify(stepRes));
    ok(stepRes.next > stepRes.prev, '下一帧按钮可逐帧前进', JSON.stringify(stepRes));

    const playRes = await ev(`(async () => {
      const s = document.querySelector('#cmpSeek');
      s.value = '0';
      s.dispatchEvent(new Event('input', { bubbles: true }));
      const btn = document.querySelector('#cmpPlayBtn');
      const v = document.querySelector('#cmpAfterVideo');
      const b = document.querySelector('#cmpBeforeVideo');
      btn.click();
      await new Promise(r => setTimeout(r, 220));
      const mid = { t: v.currentTime, bt: b.currentTime, paused: v.paused, title: btn.title };
      btn.click();
      await new Promise(r => setTimeout(r, 120));
      return { mid, endPaused: v.paused, endTitle: btn.title, endBt: b.currentTime };
    })()`);
    ok(playRes.mid.t > 0.03 && playRes.mid.bt > 0.03 && playRes.mid.paused === false && playRes.mid.title === '暂停',
      '对比播放器可播放（前后同步）', JSON.stringify(playRes));
    ok(playRes.endPaused === true && playRes.endTitle === '播放', '对比播放器可暂停', JSON.stringify(playRes));

    const dragRes = await ev(`(() => {
      const c = document.querySelector('#compare');
      const before = c.getAttribute('aria-valuenow');
      c.focus();
      c.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
      return { before, after: c.getAttribute('aria-valuenow'), pos: c.style.getPropertyValue('--pos') };
    })()`);
    ok(dragRes.before !== dragRes.after && /%$/.test(dragRes.pos), '整段对比分界线可左右调整', JSON.stringify(dragRes));

    // 返回预览：回到同一页的帧视图
    await ev(`document.querySelector('#backToFrameBtn').click()`);
    await waitFor(FRAME_PLAIN(160, 90), 15000, 'back to plain frame');
    const back1 = await ev(`({
      timelineHidden: document.querySelector('#timeline').hidden,
      cmpHidden: document.querySelector('#cmpBar').hidden,
      resultHidden: document.querySelector('#resultBar').hidden,
      startDisabled: document.querySelector('#startBtn').disabled,
    })`);
    ok(!back1.timelineHidden && back1.cmpHidden && back1.resultHidden && !back1.startDisabled,
      '「返回预览」回到帧视图且可继续调整方案', JSON.stringify(back1));

    // ---------- F. 单帧交互：选帧、换模型/输出倍率自动重算、1:1 查看 ----------
    await selectModel('#interpModel', '');
    let s0 = await frameSeq();
    await selectModel('#clarityModel', 'nomosuni-2x');
    await waitFrameSize(320, 180, 60000, s0);
    ok(true, '选择放大模型（不补帧）后自动重算当前帧');

    s0 = await frameSeq();
    await selectFrame(3);
    await waitFrameSize(320, 180, 60000, s0);
    const f3 = await ev(`(() => {
      const b = document.querySelector('#frameBefore');
      const a = document.querySelector('#frameAfter');
      return {
        badge: document.querySelector('#frameBadge').textContent,
        time: document.querySelector('#scrubTime').textContent,
        beforeW: b.naturalWidth, beforeH: b.naturalHeight,
        afterW: a.naturalWidth, afterH: a.naturalHeight,
        chip: document.querySelector('#enhanceChip').textContent,
        pos: document.querySelector('#frameBox').style.getPropertyValue('--pos'),
        scrubValue: document.querySelector('#scrubSeek').value,
      };
    })()`);
    ok(/第 4 \/ 8 帧/.test(f3.badge) && f3.time === '00:00.1 / 00:00.5' && f3.scrubValue === '3',
      '拖动时间轴选到第 4 帧', JSON.stringify(f3));
    ok(f3.beforeW === 160 && f3.beforeH === 90 && f3.afterW === 320 && f3.afterH === 180,
      '选帧后原片仍是 160×90、处理后 320×180', JSON.stringify(f3));
    ok(/^320×180 · .+ 秒$/.test(f3.chip) && /^50(\.0+)?%$/.test(f3.pos), '换帧后对比滑块回到 50%', JSON.stringify({ chip: f3.chip, pos: f3.pos }));

    s0 = await frameSeq();
    await selectModel('#clarityModel', 'animejanai-v3-sharp-2x');
    const chipJanai = await waitFrameSize(320, 180, 90000, s0);
    const janai = await ev(`({
      chip: document.querySelector('#enhanceChip').textContent,
      outHidden: document.querySelector('#outScaleRow').hidden,
      opts: [...document.querySelector('#outScaleSelect').options].map(o => o.value),
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
    })`);
    ok((await frameSeq()) > s0, '换模型后重新计算了这一帧（seq 增加）');
    ok(janai.chip === chipJanai && /^320×180 · .+ 秒$/.test(janai.chip), '动漫锐利 2× 单帧输出 320×180', janai.chip);
    ok(!janai.outHidden && janai.opts.join(',') === '2,1' && /输出 320×180/.test(janai.hint), '2× 模型输出倍率选项与提示', JSON.stringify(janai));
    ok(/320×180/.test(janai.summary), '2× 模型摘要', janai.summary);

    s0 = await frameSeq();
    await selectModel('#clarityModel', 'realplksr-webphoto-4x');
    await waitFrameSize(640, 360, 120000, s0);
    const sp = await ev(`({
      outHidden: document.querySelector('#outScaleRow').hidden,
      scale: document.querySelector('#outScaleSelect').value,
      opts: [...document.querySelector('#outScaleSelect').options].map(o => o.value),
      chip: document.querySelector('#enhanceChip').textContent,
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
    })`);
    ok(!sp.outHidden && sp.scale === '4' && sp.opts.join(',') === '4,2,1', '4× 模型默认输出模型直出倍率（4×）', JSON.stringify(sp));
    ok(/^640×360 · .+ 秒$/.test(sp.chip) && /输出 640×360/.test(sp.hint), '4× 模型默认输出 640×360', JSON.stringify({ chip: sp.chip, hint: sp.hint }));

    s0 = await frameSeq();
    await selectOutScale('2');
    const chipSs = await waitFrameSize(320, 180, 120000, s0);
    const ssFrame = await ev(`({
      chip: document.querySelector('#enhanceChip').textContent,
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
      scale: document.querySelector('#outScaleSelect').value,
    })`);
    ok(ssFrame.scale === '2' && /^320×180 · 4× 超采样到 2× · .+ 秒$/.test(chipSs), '手动选 2× 超采样：单帧标签显示 4×→2×', chipSs);
    ok(/输出 320×180/.test(ssFrame.hint) && /4× 超采样到 2×/.test(ssFrame.hint), '超采样单帧提示', ssFrame.hint);
    ok(/320×180/.test(ssFrame.summary) && /4× 超采样到 2×/.test(ssFrame.summary), '超采样摘要', ssFrame.summary);

    s0 = await frameSeq();
    await selectOutScale('1');
    const chipOne = await waitFrameSize(160, 90, 120000, s0);
    const ssOne = await ev(`({
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
      scale: document.querySelector('#outScaleSelect').value,
    })`);
    ok(ssOne.scale === '1' && /^160×90 · 4× 超采样到 1× · .+ 秒$/.test(chipOne), '选 1×：先 4× 超分再缩回原分辨率', chipOne);
    ok(/输出 160×90/.test(ssOne.hint) && /4× 超采样到 1×/.test(ssOne.hint) && /1×/.test(ssOne.summary), '1× 超采样提示与摘要', JSON.stringify(ssOne));

    s0 = await frameSeq();
    await selectModel('#clarityModel', 'nomosuni-2x');
    const chipBack = await waitFrameSize(320, 180, 90000, s0);
    const backScale = await ev(`({ scale: document.querySelector('#outScaleSelect').value, opts: [...document.querySelector('#outScaleSelect').options].map(o => o.value) })`);
    ok(chipBack && backScale.scale === '2' && backScale.opts.join(',') === '2,1', '换回 2× 模型 → 输出倍率复位为 2×（320×180）', JSON.stringify(backScale));

    // ---------- F2. 放大预览：滚轮缩放 / 拖动平移 / 1:1 / 放大镜 / 大图模式 ----------
    const zoomInfo = () => ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      return {
        k: parseFloat(box.style.getPropertyValue('--k')) || 1,
        tx: parseFloat(box.style.getPropertyValue('--tx')) || 0,
        ty: parseFloat(box.style.getPropertyValue('--ty')) || 0,
        pct: document.querySelector('#zoomPct').textContent,
        zoomed: box.classList.contains('is-zoomed'),
        fitOn: document.querySelector('#zoomFitBtn').classList.contains('is-on'),
        oneOn: document.querySelector('#zoom1Btn').classList.contains('is-on'),
        boxW: r.width, boxH: r.height,
        tfAfter: getComputedStyle(document.querySelector('#frameZoomAfter')).transform,
        tfBefore: getComputedStyle(document.querySelector('#frameZoomBefore')).transform,
        clipBefore: getComputedStyle(document.querySelector('.frame-layer-before')).clipPath,
      };
    })()`);

    // 适应状态下先确认层级：原片裁剪在层上（视口坐标），缩放平移在内层
    const fit0 = await zoomInfo();
    ok(Math.abs(fit0.k - 1) < 0.001 && fit0.tx === 0 && fit0.ty === 0 && fit0.fitOn && !fit0.oneOn && fit0.pct === '100%',
      '初始为适应窗口（100%）', JSON.stringify(fit0));
    ok(/inset\(/.test(fit0.clipBefore), '原片裁剪在视口层（放大后仍按屏幕比例切分）', fit0.clipBefore);

    // 滚轮以光标为锚点放大
    const wheelRes = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      const cx = r.left + r.width * 0.72;
      const cy = r.top + r.height * 0.42;
      box.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, clientX: cx, clientY: cy, bubbles: true, cancelable: true }));
      return {
        k: parseFloat(box.style.getPropertyValue('--k')),
        tx: parseFloat(box.style.getPropertyValue('--tx')),
        ty: parseFloat(box.style.getPropertyValue('--ty')),
        pct: document.querySelector('#zoomPct').textContent,
        zoomed: box.classList.contains('is-zoomed'),
        fitOn: document.querySelector('#zoomFitBtn').classList.contains('is-on'),
        tf: getComputedStyle(document.querySelector('#frameZoomAfter')).transform,
      };
    })()`);
    ok(Math.abs(wheelRes.k - 1.2) < 0.01 && /^120%$/.test(wheelRes.pct) && wheelRes.zoomed && !wheelRes.fitOn,
      '滚轮放大到 120%', JSON.stringify(wheelRes));
    ok(wheelRes.tx < 0 && wheelRes.ty < 0, '以光标位置为锚点放大（右下方内容保持在光标下）', JSON.stringify(wheelRes));
    ok(/^matrix\(1\.2/.test(wheelRes.tf), '缩放作用于画面内层（两层同步）', wheelRes.tf);

    // 放大后：远离分界线拖动 = 平移
    const panRes = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      const sx = r.left + r.width * 0.85, sy = r.top + r.height * 0.7;
      const before = { tx: parseFloat(box.style.getPropertyValue('--tx')), ty: parseFloat(box.style.getPropertyValue('--ty')), pos: box.getAttribute('aria-valuenow') };
      box.dispatchEvent(new PointerEvent('pointerdown', { pointerId: 41, button: 0, clientX: sx, clientY: sy, bubbles: true, cancelable: true }));
      box.dispatchEvent(new PointerEvent('pointermove', { pointerId: 41, clientX: sx + 36, clientY: sy + 18, bubbles: true }));
      box.dispatchEvent(new PointerEvent('pointerup', { pointerId: 41, clientX: sx + 36, clientY: sy + 18, bubbles: true }));
      const after = { tx: parseFloat(box.style.getPropertyValue('--tx')), ty: parseFloat(box.style.getPropertyValue('--ty')), pos: box.getAttribute('aria-valuenow'), panning: box.classList.contains('is-panning') };
      return { before, after, boxW: r.width, boxH: r.height };
    })()`);
    ok(Math.abs(panRes.after.tx - panRes.before.tx - 36) < 2 && Math.abs(panRes.after.ty - panRes.before.ty - 18) < 2,
      '放大后拖动画面可平移', JSON.stringify(panRes));
    ok(panRes.after.pos === panRes.before.pos && !panRes.after.panning, '平移不改动分界线位置，结束后恢复光标', JSON.stringify(panRes.after));

    // 放大后：在分界线附近拖动 = 仍拖分界线
    const divRes = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      const cur = Number(box.getAttribute('aria-valuenow'));
      const divX = r.left + r.width * cur / 100;
      const y = r.top + r.height * 0.5;
      const tx0 = parseFloat(box.style.getPropertyValue('--tx'));
      box.dispatchEvent(new PointerEvent('pointerdown', { pointerId: 42, button: 0, clientX: divX + 3, clientY: y, bubbles: true, cancelable: true }));
      box.dispatchEvent(new PointerEvent('pointermove', { pointerId: 42, clientX: r.left + r.width * 0.62, clientY: y, bubbles: true }));
      box.dispatchEvent(new PointerEvent('pointerup', { pointerId: 42, clientX: r.left + r.width * 0.62, clientY: y, bubbles: true }));
      return {
        before: cur,
        after: Number(box.getAttribute('aria-valuenow')),
        tx0,
        tx1: parseFloat(box.style.getPropertyValue('--tx')),
        k: parseFloat(box.style.getPropertyValue('--k')),
      };
    })()`);
    ok(divRes.after >= 59 && divRes.after <= 65 && divRes.tx1 === divRes.tx0 && Math.abs(divRes.k - 1.2) < 0.01,
      '放大后在分界线附近拖动仍是拖分界线（不改平移/缩放）', JSON.stringify(divRes));

    // 键盘 + / - / 0
    const keyZoom = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      box.focus();
      box.dispatchEvent(new KeyboardEvent('keydown', { key: '+', bubbles: true, cancelable: true }));
      const plus = parseFloat(box.style.getPropertyValue('--k'));
      box.dispatchEvent(new KeyboardEvent('keydown', { key: '-', bubbles: true, cancelable: true }));
      const minus = parseFloat(box.style.getPropertyValue('--k'));
      box.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true }));
      const zero = parseFloat(box.style.getPropertyValue('--k'));
      return { plus, minus, zero, tx: parseFloat(box.style.getPropertyValue('--tx')) };
    })()`);
    ok(Math.abs(keyZoom.plus - 1.2 * 1.25) < 0.01 && Math.abs(keyZoom.minus - 1.2) < 0.01 && Math.abs(keyZoom.zero - 1) < 0.001 && keyZoom.tx === 0,
      '键盘 + / - / 0 缩放与复位', JSON.stringify(keyZoom));

    // 双击：适应 → 1:1 → 适应
    const dbl = await ev(`(async () => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      box.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 }));
      await new Promise(r => setTimeout(r, 80));
      const one = {
        k: parseFloat(box.style.getPropertyValue('--k')),
        tx: parseFloat(box.style.getPropertyValue('--tx')),
        pct: document.querySelector('#zoomPct').textContent,
        oneOn: document.querySelector('#zoom1Btn').classList.contains('is-on'),
        fitOn: document.querySelector('#zoomFitBtn').classList.contains('is-on'),
        boxW: r.width,
      };
      box.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 }));
      await new Promise(r => setTimeout(r, 80));
      return { one, fit: { k: parseFloat(box.style.getPropertyValue('--k')), fitOn: document.querySelector('#zoomFitBtn').classList.contains('is-on'), tx: parseFloat(box.style.getPropertyValue('--tx')) } };
    })()`);
    ok(Math.abs(dbl.one.k - 320 / dbl.one.boxW) < 0.01 && dbl.one.oneOn && !dbl.one.fitOn && /^\d+%$/.test(dbl.one.pct),
      '双击切到 1:1（按处理后 320 像素宽换算倍率）', JSON.stringify(dbl.one));
    ok(Math.abs(dbl.fit.k - 1) < 0.001 && dbl.fit.fitOn && dbl.fit.tx === 0, '再双击回到适应窗口', JSON.stringify(dbl.fit));

    // 1:1 按钮 / 适应按钮
    const oneBtn = await ev(`(async () => {
      const box = document.querySelector('#frameBox');
      document.querySelector('#zoom1Btn').click();
      await new Promise(r => setTimeout(r, 60));
      const one = {
        k: parseFloat(box.style.getPropertyValue('--k')),
        oneOn: document.querySelector('#zoom1Btn').classList.contains('is-on'),
        tx: parseFloat(box.style.getPropertyValue('--tx')),
        boxW: box.getBoundingClientRect().width,
      };
      document.querySelector('#zoomFitBtn').click();
      await new Promise(r => setTimeout(r, 60));
      return { one, k2: parseFloat(box.style.getPropertyValue('--k')), fitOn: document.querySelector('#zoomFitBtn').classList.contains('is-on') };
    })()`);
    ok(Math.abs(oneBtn.one.k - 320 / oneBtn.one.boxW) < 0.01 && oneBtn.one.oneOn && oneBtn.one.tx > 0,
      '「1:1」按钮按处理后像素宽换算（小图居中显示）', JSON.stringify(oneBtn.one));
    ok(Math.abs(oneBtn.k2 - 1) < 0.001 && oneBtn.fitOn, '「适应」按钮恢复 100%', JSON.stringify({ k2: oneBtn.k2 }));

    // + / − 按钮
    const stepBtn = await ev(`(async () => {
      const box = document.querySelector('#frameBox');
      document.querySelector('#zoomInBtn').click();
      await new Promise(r => setTimeout(r, 40));
      const zin = parseFloat(box.style.getPropertyValue('--k'));
      document.querySelector('#zoomOutBtn').click();
      await new Promise(r => setTimeout(r, 40));
      const zout = parseFloat(box.style.getPropertyValue('--k'));
      return { zin, zout };
    })()`);
    ok(Math.abs(stepBtn.zin - 1.25) < 0.01 && Math.abs(stepBtn.zout - 1) < 0.001, '＋/－ 按钮缩放', JSON.stringify(stepBtn));

    // 放大镜
    const loupe = await ev(`(async () => {
      const box = document.querySelector('#frameBox');
      const btn = document.querySelector('#loupeBtn');
      btn.click();
      await new Promise(r => setTimeout(r, 60));
      const r = box.getBoundingClientRect();
      const cx = r.left + r.width * 0.6, cy = r.top + r.height * 0.45;
      box.dispatchEvent(new PointerEvent('pointermove', { pointerId: 43, clientX: cx, clientY: cy, bubbles: true }));
      const el = document.querySelector('#frameLoupe');
      const lb = document.querySelector('#loupeBefore');
      const la = document.querySelector('#loupeAfter');
      const s1 = {
        on: btn.classList.contains('is-on'),
        aria: btn.getAttribute('aria-pressed'),
        hidden: el.hidden,
        off: el.classList.contains('is-off'),
        bgB: lb.style.backgroundImage.slice(-96),
        bgA: la.style.backgroundImage.slice(-96),
        bgSize: lb.style.backgroundSize,
        bgPos: lb.style.backgroundPosition,
        samePos: lb.style.backgroundPosition === la.style.backgroundPosition,
        zoomTag: document.querySelector('#loupeZoomTag').textContent,
        transform: el.style.transform,
        rect: (() => { const q = el.getBoundingClientRect(); return { w: q.width, h: q.height }; })(),
      };
      box.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, clientX: cx, clientY: cy, bubbles: true, cancelable: true }));
      const s2 = { zoomTag: document.querySelector('#loupeZoomTag').textContent, k: parseFloat(box.style.getPropertyValue('--k')) };
      btn.click();
      await new Promise(r => setTimeout(r, 40));
      return { s1, s2, offHidden: el.hidden, offAria: btn.getAttribute('aria-pressed') };
    })()`);
    ok(loupe.s1.on && loupe.s1.aria === 'true' && !loupe.s1.hidden && !loupe.s1.off, '放大镜开关打开并显示浮窗', JSON.stringify(loupe.s1));
    ok(/frame_\d+_before\.png\?v=\d+/.test(loupe.s1.bgB) && /frame_\d+_after\.png\?v=\d+/.test(loupe.s1.bgA) && loupe.s1.samePos,
      '放大镜显示原片与处理后同一局部（同一位置/缩放）', JSON.stringify({ b: loupe.s1.bgB, a: loupe.s1.bgA }));
    ok(/px/.test(loupe.s1.bgSize) && /translate\(/.test(loupe.s1.transform) && Math.abs(loupe.s1.rect.w - 216) < 1 && Math.abs(loupe.s1.rect.h - 156) < 1,
      '放大镜跟随光标并给出局部背景', JSON.stringify(loupe.s1));
    ok(loupe.s1.zoomTag === '3×' && loupe.s2.zoomTag === '4×' && Math.abs(loupe.s2.k - 1) < 0.001, '放大镜开启时滚轮调放大镜倍率（不动舞台缩放）', JSON.stringify(loupe.s2));
    ok(loupe.offHidden && loupe.offAria === 'false', '放大镜可关闭', JSON.stringify({ hidden: loupe.offHidden, aria: loupe.offAria }));

    // 放大 + 放大镜截图
    await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      box.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, clientX: r.left + r.width * 0.55, clientY: r.top + r.height * 0.5, bubbles: true, cancelable: true }));
      box.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, clientX: r.left + r.width * 0.55, clientY: r.top + r.height * 0.5, bubbles: true, cancelable: true }));
      document.querySelector('#loupeBtn').click();
      box.dispatchEvent(new PointerEvent('pointermove', { pointerId: 44, clientX: r.left + r.width * 0.6, clientY: r.top + r.height * 0.45, bubbles: true }));
    })()`);
    await sleep(250);
    await shot('14-zoom-loupe');
    // 清掉放大镜与缩放，准备大图模式
    await ev(`(() => {
      const box = document.querySelector('#frameBox');
      document.querySelector('#loupeBtn').click();
      document.querySelector('#zoomFitBtn').click();
      const r = box.getBoundingClientRect();
      box.dispatchEvent(new PointerEvent('pointermove', { pointerId: 45, clientX: r.left + 5, clientY: r.top + 5, bubbles: true }));
    })()`);

    // 大图模式
    const big = await ev(`(async () => {
      const box = document.querySelector('#frameBox');
      const w0 = box.getBoundingClientRect().width;
      document.querySelector('#bigViewBtn').click();
      await new Promise(r => setTimeout(r, 200));
      const w1 = box.getBoundingClientRect().width;
      const s1 = {
        big: document.querySelector('.workspace').classList.contains('is-big'),
        panelDisplay: getComputedStyle(document.querySelector('#panel')).display,
        w0, w1,
        on: document.querySelector('#bigViewBtn').classList.contains('is-on'),
        aria: document.querySelector('#bigViewBtn').getAttribute('aria-pressed'),
        k: parseFloat(box.style.getPropertyValue('--k')),
      };
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      await new Promise(r => setTimeout(r, 200));
      return {
        s1,
        bigAfter: document.querySelector('.workspace').classList.contains('is-big'),
        panelAfter: getComputedStyle(document.querySelector('#panel')).display,
        w2: box.getBoundingClientRect().width,
      };
    })()`);
    ok(big.s1.big && big.s1.panelDisplay === 'none' && big.s1.w1 > big.s1.w0 + 100 && big.s1.on && big.s1.aria === 'true',
      '大图模式隐藏方案栏并放大舞台', JSON.stringify(big.s1));
    ok(!big.bigAfter && big.panelAfter !== 'none' && Math.abs(big.w2 - big.s1.w0) < 2,
      'Esc 退出大图模式恢复布局', JSON.stringify({ bigAfter: big.bigAfter, panelAfter: big.panelAfter, w2: big.w2, w0: big.s1.w0 }));

    // 大图模式截图（再进一次）
    await ev(`document.querySelector('#bigViewBtn').click()`);
    await sleep(250);
    await shot('15-bigview');
    await ev(`document.querySelector('#bigViewBtn').click()`);
    await sleep(200);

    // 单帧对比滑块键盘调整
    const fk = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const before = box.getAttribute('aria-valuenow');
      box.focus();
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
      return { before, after: box.getAttribute('aria-valuenow'), pos: box.style.getPropertyValue('--pos') };
    })()`);
    ok(fk.before !== fk.after && /%$/.test(fk.pos), '单帧对比分界线可键盘调整', JSON.stringify(fk));

    // ---------- G. 4 个放大模型逐帧跑通 ----------
    for (const [id, w, h] of [
      ['nomosuni-2x', 320, 180],
      ['realplksr-webphoto-4x', 640, 360],
      ['animevideov3-4x', 640, 360],
      ['animejanai-v3-sharp-2x', 320, 180],
    ]) {
      s0 = await frameSeq();
      await selectModel('#clarityModel', id);
      const chip = await waitFrameSize(w, h, 120000, s0);
      ok(new RegExp('^' + w + '×' + h + ' · ').test(chip), `单帧模型 ${id} 跑通（${w}×${h}）`, chip);
    }

    // ---------- H. 整段高清放大 → 最近处理 ----------
    const beforeRunTasks = taskCount();
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(VIEW_IS('proc'), 8000, 'proc view (clarity)');
    await waitFor(VIEW_IS('result'), 180000, 'result view (clarity)');
    await waitFor(READY_VIDEO, 20000, 'compare player (clarity)');
    await sleep(300);
    const done2 = await ev(`(() => {
      const sub = document.querySelector('#resultSub').textContent;
      return {
        sub,
        barHidden: document.querySelector('#cmpBar').hidden,
        resultHidden: document.querySelector('#resultBar').hidden,
        framesMode: document.querySelector('#compare').classList.contains('is-frames'),
        beforeWrapFilter: getComputedStyle(document.querySelector('.compare-before-wrap')).filter,
        beforeImgFilter: getComputedStyle(document.querySelector('.compare-before')).filter,
      };
    })()`);
    ok(/tiny_clear\.mp4/.test(done2.sub) && /320×180/.test(done2.sub), '放大结果信息', done2.sub);
    ok(/显卡加速/.test(done2.sub), '放大也走显卡编码', done2.sub);
    ok(!done2.barHidden && !done2.resultHidden && !done2.framesMode, '放大结果可直接播放对比', JSON.stringify(done2));
    ok(done2.beforeWrapFilter === 'none' && done2.beforeImgFilter === 'none', '整段对比的原片层没有滤镜（放大）', JSON.stringify(done2));
    await shot('06-result-clarity');
    ok(fs.existsSync(OUT_CLEAR), '放大输出文件存在', OUT_CLEAR);
    const probeClear = probeOut(OUT_CLEAR);
    ok(/^320,180,16\/1,8$/.test(probeClear), '放大产物 320×180 · 16fps · 8 帧', probeClear);

    const taskCountAfterClarity = taskCount();
    ok(taskCountAfterClarity === beforeRunTasks + 1, '整段处理写入任务记录', `${beforeRunTasks} -> ${taskCountAfterClarity}`);

    // 空状态：最近处理
    await ev(`document.querySelector('#changeFileBtn').click()`);
    await waitFor(`document.querySelector('.screen.empty.is-active') !== null`, 5000, 'empty screen');
    await waitFor(`document.querySelectorAll('#recentList .recent-item').length >= 1`, 8000, 'recent items');
    const recent = await ev(`(() => {
      const it = document.querySelector('#recentList .recent-item');
      const img = it.querySelector('.recent-thumb img');
      return {
        sectionHidden: document.querySelector('#recentSection').hidden,
        count: document.querySelectorAll('#recentList .recent-item').length,
        name: it.querySelector('.recent-name').textContent,
        meta: it.querySelector('.recent-meta').textContent,
        thumb: img ? img.src.slice(0, 23) : '',
      };
    })()`);
    ok(!recent.sectionHidden && recent.count >= 1, '最近处理有记录', JSON.stringify(recent));
    ok(/tiny_clear\.mp4/.test(recent.name) && /来自 tiny\.mp4/.test(recent.meta), '最近处理条目信息', JSON.stringify(recent));
    ok(recent.thumb === 'data:image/jpeg;base64,', '最近处理带真实缩略图', recent.thumb);
    await sleep(250);
    await shot('07-empty-recent');

    // 点最近处理：直接在这页看整段对比
    await ev(`document.querySelector('#recentList .recent-item').click()`);
    await waitFor(`document.querySelector('.screen.workspace.is-active') !== null`, 8000, 'workspace from recent');
    await waitFor(VIEW_IS('result'), 15000, 'result view from recent');
    await waitFor(READY_VIDEO, 20000, 'compare player (recent)');
    await sleep(250);
    const recentView = await ev(`({
      sub: document.querySelector('#resultSub').textContent,
      dur: document.querySelector('#cmpAfterVideo').duration,
      barHidden: document.querySelector('#cmpBar').hidden,
      resultHidden: document.querySelector('#resultBar').hidden,
      name: document.querySelector('#fileName').textContent,
    })`);
    ok(/tiny_clear\.mp4/.test(recentView.sub) && /来自 tiny\.mp4/.test(recentView.sub), '最近处理可点开查看对比', recentView.sub);
    ok(!recentView.resultHidden && !recentView.barHidden && recentView.dur > 0, '最近处理对比播放器就绪', JSON.stringify(recentView));
    ok(recentView.name === 'tiny.mp4', '最近处理恢复原视频信息', recentView.name);
    await shot('08-recent-result');

    // 返回预览：后台已把这一帧准备好
    await ev(`document.querySelector('#backToFrameBtn').click()`);
    await waitFrameSize(320, 180, 90000, 0);
    ok(true, '最近处理返回预览 → 当前帧可对比');

    // ---------- I. 一起做（放大 + 补帧） ----------
    s0 = await frameSeq();
    await selectModel('#interpModel', 'rife-4.26');
    await waitFrameSize(320, 180, 120000, s0);
    s0 = await frameSeq();
    await selectModel('#clarityModel', 'animevideov3-4x');
    await waitFrameSize(640, 360, 120000, s0);
    const bothCfg = await ev(`({
      summary: document.querySelector('#outSummary').textContent,
      tipHidden: document.querySelector('#frameTip').hidden,
      upHidden: document.querySelector('#upscaleRow').hidden,
      ipHidden: document.querySelector('#interpRow').hidden,
      outHidden: document.querySelector('#outScaleRow').hidden,
      outScale: document.querySelector('#outScaleSelect').value,
      disabled: document.querySelector('#startBtn').disabled,
      hasPreset: !!document.querySelector('#presetRow'),
    })`);
    ok(/640×360/.test(bothCfg.summary) && /60 帧/.test(bothCfg.summary), '一起做摘要 640×360 / 60 帧', bothCfg.summary);
    ok(bothCfg.tipHidden && !bothCfg.upHidden && !bothCfg.ipHidden && !bothCfg.outHidden, '一起做显示放大与补帧两行、隐藏单帧说明', JSON.stringify(bothCfg));
    ok(bothCfg.outScale === '4' && !bothCfg.hasPreset, '一起做默认 4× 直出且无预设', JSON.stringify(bothCfg));
    ok(!bothCfg.disabled, '一起做可开始', JSON.stringify(bothCfg));

    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(VIEW_IS('proc'), 8000, 'proc view (both)');
    await waitFor(VIEW_IS('result'), 240000, 'result view (both)');
    await waitFor(READY_VIDEO, 20000, 'compare player (both)');
    await sleep(300);
    const bothSub = await ev(`document.querySelector('#resultSub').textContent`);
    ok(fs.existsSync(OUT_ENHANCED) && /tiny_enhanced\.mp4/.test(bothSub) && /640×360/.test(bothSub) && /60 帧/.test(bothSub) && /显卡加速/.test(bothSub),
      '一起做跑通', bothSub);
    const probeBoth = probeOut(OUT_ENHANCED);
    ok(/^640,360,60\/1,30$/.test(probeBoth), '一起做产物 640×360 · 60fps · 30 帧（8 源帧补到 60）', probeBoth);
    await shot('09-result-both');

    // ---------- J. 超采样：720p + 4× 模型 自动缩到 2×（输出 2560×1440） ----------
    await dropFile(VIDEO720);
    await waitFor(`document.querySelector('.screen.workspace.is-active') !== null && document.querySelector('#fileName').textContent === 'tiny720.mp4'`, 15000, 'open 720p video');
    await waitFrameSize(2560, 1440, 180000, 0);
    ok(true, '720p 首帧按推荐方案自动高清化（2560×1440）');

    await selectModel('#interpModel', '');
    await sleep(200);
    s0 = await frameSeq();
    await selectModel('#clarityModel', 'animevideov3-4x');
    const ssChip = await waitFor(`(() => {
      if (document.querySelector('#viewer').dataset.view !== 'frame') return false;
      if (!document.querySelector('#frameBox').classList.contains('is-compare')) return false;
      if (!document.querySelector('#frameLoading').classList.contains('is-hidden')) return false;
      const chip = document.querySelector('#enhanceChip');
      if (chip.classList.contains('is-busy')) return false;
      const a = document.querySelector('#frameAfter');
      const seq = Number((a.getAttribute('src') || '').split('v=')[1]) || 0;
      if (seq <= ${s0} || !a.complete || a.naturalWidth !== 3840 || a.naturalHeight !== 2160) return false;
      return /超采样到 3×/.test(chip.textContent) ? chip.textContent : false;
    })()`, 240000, '720p supersample frame 3840x2160');
    ok(/3840×2160 · 4× 超采样到 3×/.test(ssChip), '720p + 4× 单帧默认 3× 超采样（4K 3840×2160）', ssChip);

    const ss = await ev(`(() => {
      const sel = document.querySelector('#outScaleSelect');
      const a = document.querySelector('#frameAfter');
      const b = document.querySelector('#frameBefore');
      const opt4 = [...sel.options].find(o => o.value === '4');
      const opt3 = [...sel.options].find(o => o.value === '3');
      return {
        outHidden: document.querySelector('#outScaleRow').hidden,
        scale: sel.value,
        opts: [...sel.options].map(o => o.value),
        opt4Disabled: !!(opt4 && opt4.disabled),
        opt4Text: opt4 ? opt4.textContent : '',
        opt3Text: opt3 ? opt3.textContent : '',
        hint: document.querySelector('#outScaleHint').textContent,
        summary: document.querySelector('#outSummary').textContent,
        beforeW: b.naturalWidth, beforeH: b.naturalHeight,
        afterW: a.naturalWidth, afterH: a.naturalHeight,
        disabled: document.querySelector('#startBtn').disabled,
      };
    })()`);
    ok(!ss.outHidden && ss.scale === '3' && ss.opts.join(',') === '4,3,2,1', '720p + 4× 默认选 3×（4× 直出超限自动降到 4K）', JSON.stringify(ss));
    ok(ss.opt4Disabled && /超出 4096 上限/.test(ss.opt4Text), '超出 4096 的 4× 选项置灰并标注', JSON.stringify({ disabled: ss.opt4Disabled, text: ss.opt4Text }));
    ok(ss.opt3Text === '3× 超采样（4K）', '3× 超采样选项标注 4K', ss.opt3Text);
    ok(ss.beforeW === 1280 && ss.beforeH === 720 && ss.afterW === 3840 && ss.afterH === 2160, '720p 原片与单帧输出尺寸（4K）', `${ss.beforeW}x${ss.beforeH} -> ${ss.afterW}x${ss.afterH}`);
    ok(/输出 3840×2160/.test(ss.hint) && /4× 超采样到 3×/.test(ss.hint), '720p + 4× 超采样提示（4K）', ss.hint);
    ok(/3840×2160/.test(ss.summary) && /4× 超采样到 3×/.test(ss.summary), '摘要显示 4× 超采样到 3×（4K）', ss.summary);
    ok(!ss.disabled, '超采样方案可开始', JSON.stringify({ disabled: ss.disabled }));
    await sleep(250);
    await shot('10-supersample-frame');

    // 手动选 2× 超采样（「先放大 4 倍再缩小 2 倍」）
    const forced = await (async () => {
      s0 = await frameSeq();
      await selectOutScale('2');
      await waitFrameSize(2560, 1440, 240000, s0);
      return ev(`({
        hint: document.querySelector('#outScaleHint').textContent,
        summary: document.querySelector('#outSummary').textContent,
        chip: document.querySelector('#enhanceChip').textContent,
        disabled: document.querySelector('#startBtn').disabled,
      })`);
    })();
    ok(!forced.disabled && /2560×1440/.test(forced.hint) && /4× 超采样到 2×/.test(forced.hint), '手动选择 2× 超采样提示', JSON.stringify(forced));
    ok(/4× 超采样到 2×/.test(forced.summary) && /4× 超采样到 2×/.test(forced.chip), '手动选择 2× 超采样（摘要与标签）', JSON.stringify(forced));
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(VIEW_IS('proc'), 8000, 'proc view 720p');
    await waitFor(VIEW_IS('result'), 300000, 'result view 720p');
    await waitFor(READY_VIDEO, 25000, 'compare player 720p');
    await sleep(300);
    const done720 = await ev(`document.querySelector('#resultSub').textContent`);
    ok(/tiny720_clear\.mp4/.test(done720) && /2560×1440/.test(done720), '超采样结果信息 2560×1440', done720);
    ok(fs.existsSync(OUT_720), '超采样输出文件存在', OUT_720);
    const probe720 = probeOut(OUT_720);
    ok(/^2560,1440,8\/1,4$/.test(probe720), '超采样产物 2560×1440 · 8fps · 4 帧（720p 4× 缩到 2×）', probe720);
    await shot('11-supersample-result');

    // ---------- K. 非 16:9 画幅（4:3）：舞台与结果都不裁切 ----------
    await dropFile(VIDEO43);
    await waitFor(`document.querySelector('.screen.workspace.is-active') !== null && document.querySelector('#fileName').textContent === 'tiny43.mp4'`, 15000, 'open 4:3 video');
    await selectModel('#interpModel', '');
    await sleep(200);
    s0 = await frameSeq();
    await selectModel('#clarityModel', 'nomosuni-2x');
    await waitFrameSize(640, 480, 120000, s0);
    const a43 = await ev(`(() => {
      const box = document.querySelector('#frameBox');
      const r = box.getBoundingClientRect();
      const b = document.querySelector('#frameBefore');
      const a = document.querySelector('#frameAfter');
      return {
        ratio: r.width / r.height,
        beforeW: b.naturalWidth, beforeH: b.naturalHeight,
        afterW: a.naturalWidth, afterH: a.naturalHeight,
        chip: document.querySelector('#enhanceChip').textContent,
      };
    })()`);
    ok(Math.abs(a43.ratio - 4 / 3) < 0.03, '4:3 单帧舞台按真实画幅显示', String(a43.ratio));
    ok(a43.beforeW === 320 && a43.beforeH === 240 && a43.afterW === 640 && a43.afterH === 480, '4:3 单帧原片/处理后尺寸正确', JSON.stringify(a43));
    ok(/^640×480 · .+ 秒$/.test(a43.chip), '4:3 单帧标签', a43.chip);
    await sleep(250);
    await shot('12-aspect43-frame');

    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(VIEW_IS('proc'), 8000, 'proc view 4:3');
    await waitFor(VIEW_IS('result'), 120000, 'result view 4:3');
    await waitFor(READY_VIDEO, 20000, 'compare player 4:3');
    await sleep(300);
    const r43 = await ev(`(() => {
      const c = document.querySelector('#compare');
      const r = c.getBoundingClientRect();
      const v = document.querySelector('#cmpAfterVideo');
      return {
        ratio: r.width / r.height,
        vw: v.videoWidth, vh: v.videoHeight,
        sub: document.querySelector('#resultSub').textContent,
      };
    })()`);
    ok(Math.abs(r43.ratio - 4 / 3) < 0.03, '4:3 结果舞台按真实画幅显示（不裁切）', String(r43.ratio));
    ok(r43.vw === 640 && r43.vh === 480, '4:3 结果视频尺寸 640×480', `${r43.vw}x${r43.vh}`);
    ok(/tiny43_clear\.mp4/.test(r43.sub) && /640×480/.test(r43.sub), '4:3 结果信息', r43.sub);
    await shot('13-aspect43-result');
    ok(fs.existsSync(OUT_43), '4:3 结果文件存在', OUT_43);
    const probe43 = probeOut(OUT_43);
    ok(/^640,480,8\/1,4$/.test(probe43), '4:3 产物 640×480 · 8fps · 4 帧', probe43);
    ok(taskCount() > taskCountAfterClarity, '后续整段处理继续写入任务记录', `${taskCountAfterClarity} -> ${taskCount()}`);

    // ---------- L. 最近处理：清空记录（只清列表，不删已生成的视频） ----------
    await ev(`document.querySelector('#changeFileBtn').click()`);
    await waitFor(`document.querySelector('.screen.empty.is-active') !== null`, 5000, 'empty screen for clear');
    await waitFor(`document.querySelectorAll('#recentList .recent-item').length >= 1`, 8000, 'recent items before clear');
    await ev(`document.querySelector('#recentClearBtn').click()`);
    const armed = await ev(`({
      text: document.querySelector('#recentClearBtn').textContent,
      cls: document.querySelector('#recentClearBtn').classList.contains('is-confirm'),
      count: document.querySelectorAll('#recentList .recent-item').length,
    })`);
    ok(armed.cls && /确认清空/.test(armed.text) && armed.count >= 1, '清空按钮第一次点击进入确认态', JSON.stringify(armed));
    await ev(`document.querySelector('#recentClearBtn').click()`);
    await waitFor(`document.querySelector('#recentSection').hidden === true`, 8000, 'recent cleared');
    const afterClear = await ev(`({ count: document.querySelectorAll('#recentList .recent-item').length, text: document.querySelector('#recentClearBtn').textContent })`);
    const storeAfterClear = JSON.parse(fs.readFileSync(path.join(E, 'data/tasks.json'), 'utf8'));
    ok(afterClear.count === 0 && afterClear.text === '清空' && !(storeAfterClear.tasks || []).some(t => t.status === 'done'),
      '清空最近处理记录（tasks.json 中已完成记录被移除）', JSON.stringify(afterClear));
    ok(fs.existsSync(OUT_CLEAR) && fs.existsSync(OUT_ENHANCED) && fs.existsSync(OUT_720) && fs.existsSync(OUT_43),
      '清空记录不会删除已生成的视频', 'files kept');
    await sleep(200);
    await shot('14-recent-cleared');

    console.log('console:', consoleMsgs.slice(-10));
  } finally {
    cleanup();
  }
}

main().then(() => {
  console.log(`\nRESULT ${passed} passed, ${failed} failed`);
  process.exit(failed ? 1 : 0);
}).catch((e) => {
  console.log('FATAL', e.message);
  console.log('console tail:', consoleMsgs.slice(-15));
  console.log(`\nRESULT ${passed} passed, ${failed + 1} failed`);
  process.exit(1);
});
