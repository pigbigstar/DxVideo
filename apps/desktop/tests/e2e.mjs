// 桌面应用端到端自测（可选，开发用）
//
// 做法：启动真实的 DxVideo.exe（带一个命令行视频），打开 WebView2 远程调试端口，
// 用 CDP 驱动界面点击并断言界面状态、生成的文件。跑一遍约 1 分钟。
//
// 用法：node apps/desktop/tests/e2e.mjs
// 可用环境变量：
//   DXVIDEO_E2E_APP          桌面 exe 路径（默认 apps/desktop/target/release/DxVideo.exe）
//   DXVIDEO_E2E_DIR      测试工作目录（默认 <系统临时目录>/dxvideo-e2e）
//   DXVIDEO_E2E_MODELS_SRC   模型来源目录（默认 docs/poc/cache；也可以指 %LOCALAPPDATA%\DxVideo\models）
//   DXVIDEO_E2E_RUNTIME_SRC  运行库目录（默认 docs/poc/cache/ort-runtime；或 %LOCALAPPDATA%\DxVideo\runtime）
//   FFMPEG             ffmpeg 可执行文件（默认 docs/poc/cache/ffmpeg/bin 里的缓存，其次 PATH）
//   DXVIDEO_E2E_WV2_ARGS     附加的 WebView2 浏览器参数（默认 --no-sandbox，见下方说明）
//   DXVIDEO_E2E_BUNDLED  设为 1 时模拟“绿色版”：不往数据目录拷模型/运行库，验证应用能从 exe 同目录找到它们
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
const MODELS_SRC = process.env.DXVIDEO_E2E_MODELS_SRC || path.join(ROOT, 'docs/poc/cache');
const RUNTIME_SRC = process.env.DXVIDEO_E2E_RUNTIME_SRC || path.join(ROOT, 'docs/poc/cache/ort-runtime');
const PORT = Number(process.env.DXVIDEO_E2E_PORT || 9224);
/*
 * 说明：Chromium 渲染进程的沙箱在受限的自动化环境里可能起不来（界面会一片空白），
 * 所以测试里的 WebView2 默认带 --no-sandbox；正常双击启动不需要它。
 */
const WV2_ARGS = process.env.DXVIDEO_E2E_WV2_ARGS || '--no-sandbox';
const BUNDLED = process.env.DXVIDEO_E2E_BUNDLED === '1';

const VIDEO = path.join(E, 'tiny.mp4');
const VIDEO720 = path.join(E, 'tiny720.mp4');
const taskCount = () => {
  try {
    const store = JSON.parse(fs.readFileSync(path.join(E, 'data/tasks.json'), 'utf8'));
    return (store.tasks || []).length;
  } catch (_) {
    return 0;
  }
};
const OUT_SMOOTH = path.join(E, 'tiny_smooth.mp4');
const OUT_CLEAR = path.join(E, 'tiny_clear.mp4');
const OUT_ENHANCED = path.join(E, 'tiny_enhanced.mp4');
const OUT_720 = path.join(E, 'tiny720_clear.mp4');
const SHOTS = path.join(E, 'shots');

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
  for (const f of [OUT_SMOOTH, OUT_CLEAR, OUT_ENHANCED, OUT_720]) { try { fs.unlinkSync(f); } catch (_) {} }

  if (!fs.existsSync(APP)) throw new Error(`找不到桌面 exe：${APP}（先运行 bash scripts/build-desktop.sh）`);
  if (!BUNDLED) for (const [src, dst] of [
    ['nomosuni2x_fp16.onnx', 'data/models/nomosuni2x_fp16.onnx'],
    ['modernspan2x_fp16.onnx', 'data/models/modernspan2x_fp16.onnx'],
    ['esrgan_x4plus_anime_fp16.onnx', 'data/models/esrgan_x4plus_anime_fp16.onnx'],
    ['span4x_fp16.onnx', 'data/models/span4x_fp16.onnx'],
    ['deh264_fp16.onnx', 'data/models/deh264_fp16.onnx'],
    ['rife/rife426.onnx', 'data/models/rife/rife426.onnx'],
  ]) {
    const d = path.join(E, dst);
    if (!fs.existsSync(d)) fs.copyFileSync(path.join(MODELS_SRC, src), d);
  }
  if (!BUNDLED) {
    for (const dll of ['onnxruntime.dll', 'DirectML.dll']) {
      const d = path.join(E, 'data/runtime', dll);
      if (!fs.existsSync(d)) fs.copyFileSync(path.join(RUNTIME_SRC, dll), d);
    }
    const worker = path.join(path.dirname(APP), 'dxvideo-worker.exe');
    if (!fs.existsSync(worker)) {
      fs.copyFileSync(path.join(ROOT, 'target/release/dxvideo-worker.exe'), worker);
    }
  }
  if (!fs.existsSync(VIDEO)) {
    execFileSync(FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=160x90:rate=16:duration=0.5',
      '-f', 'lavfi', '-i', 'sine=frequency=440:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest', VIDEO]);
  }
  if (!fs.existsSync(VIDEO720)) {
    // 720p 源：4× 模型会得到 5120×2880（超过 H.264 硬件编码上限 4096），用于超采样测试
    execFileSync(FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=1280x720:rate=8:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', VIDEO720]);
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

const READY_VIDEO = `(() => {
  const c = document.querySelector('#compare');
  const v = document.querySelector('#cmpAfterVideo');
  const b = document.querySelector('#cmpBeforeVideo');
  if (!document.querySelector('.screen.done.is-active')) return false;
  return !c.classList.contains('is-frames') && v.readyState >= 2 && b.readyState >= 2
    && !document.querySelector('#cmpBar').hidden
    && document.querySelector('#compareLoading').classList.contains('is-hidden');
})()`;

async function shot(name) {
  const r = await send('Page.captureScreenshot', { format: 'png' });
  fs.writeFileSync(path.join(SHOTS, `${name}.png`), Buffer.from(r.data, 'base64'));
}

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

    // ---------- A. 启动即载入命令行视频 ----------
    await waitFor(`!!(window.__TAURI__ && document.querySelector('.screen.loaded.is-active'))`, 15000, 'loaded screen');
    const boot = await ev(`(() => {
      const r = {};
      r.name = document.querySelector('#fileName').textContent;
      r.meta = document.querySelector('#fileMeta').textContent;
      r.hw = document.querySelector('#hwInfo span').textContent;
      r.upOpts = [...document.querySelector('#clarityModel').options].map(o => o.value);
      r.ipOpts = [...document.querySelector('#interpModel').options].map(o => o.value);
      r.upLabels = [...document.querySelector('#clarityModel').options].map(o => o.textContent);
      r.ipLabels = [...document.querySelector('#interpModel').options].map(o => o.textContent);
      r.cards = [...document.querySelectorAll('.card')].map(c => ({card:c.dataset.card, badge:!c.querySelector('.badge').hidden}));
      r.summary = document.querySelector('#outSummary').textContent;
      r.thumb = (document.querySelector('#fileThumb').src || '').slice(0, 23);
      return r;
    })()`);
    ok(boot.name === 'tiny.mp4', '文件名', boot.name);
    ok(/160×90/.test(boot.meta), '视频信息含 160×90', boot.meta);
    ok(boot.thumb.startsWith('data:image/jpeg'), '缩略图已生成', boot.thumb);
    ok(/显卡编码/.test(boot.hw) && /DirectML/.test(boot.hw), '硬件加速信息', boot.hw);
    ok(boot.upOpts.length === 6 && boot.upOpts[1] === 'nomosuni-2x', '放大模型列表（6 项）', JSON.stringify(boot.upOpts));
    ok(boot.ipOpts.length === 2 && boot.ipOpts[1] === 'rife-4.26', '补帧方案列表（2 项）', JSON.stringify(boot.ipOpts));
    ok(boot.upLabels.some(t => t.includes('（2x-NomosUni_span_multijpg）'))
      && boot.upLabels.some(t => t.includes('（2x-ModernSpanimationV1）'))
      && boot.ipLabels.some(t => t.includes('（RIFE 4.26）')), '选项附原模型名', JSON.stringify(boot.upLabels));
    ok(boot.cards.some(c => c.badge), '有推荐角标');
    ok(/MP4/.test(boot.summary), '输出摘要含 MP4', boot.summary);
    await sleep(300);
    await shot('01-loaded');

    // ---------- B. 更多设置 ----------
    await ev(`document.querySelector('#gearBtn').click()`);
    await sleep(350);
    const sheet = await ev(`({
      open: document.querySelector('#sheet').classList.contains('open'),
      aria: document.querySelector('#sheet').getAttribute('aria-hidden'),
      dir: document.querySelector('#outDir').textContent,
      hw: document.querySelector('#hwInfo span').textContent,
      modelsDir: document.querySelector('#modelsDir').textContent,
    })`);
    ok(sheet.open && sheet.aria === 'false', '设置面板打开', JSON.stringify(sheet));
    ok(/一起|原视频/.test(sheet.dir), '保存位置文案', sheet.dir);
    ok(/推理：显卡（DirectML）/.test(sheet.hw) && /编码：/.test(sheet.hw), '硬件加速两行说明', sheet.hw);
    ok(/models/i.test(sheet.modelsDir), '模型文件夹路径显示', sheet.modelsDir);
    const diag = await ev(`window.__TAURI__.core.invoke('diagnostics')`);
    ok(/视频编码：/.test(diag) && /模型：/.test(diag) && /导出格式：MP4/.test(diag), '诊断信息内容', diag);
    ok(/ffmpeg：ffmpeg version n8/.test(diag), '诊断信息含 FFmpeg 版本', diag.split('\n').find(l => l.startsWith('ffmpeg：')) || diag);
    ok(!/zxc/i.test(diag), '诊断信息不含用户名', diag);
    await shot('02-sheet');
    await ev(`document.querySelector('#sheetClose').click()`);
    await sleep(250);

    // ---------- C. 选「补帧」 ----------
    await ev(`document.querySelector('.card[data-card="smoothness"]').click()`);
    await sleep(200);
    const c1 = await ev(`({
      upHidden: document.querySelector('#upscaleRow').hidden,
      ipHidden: document.querySelector('#interpRow').hidden,
      summary: document.querySelector('#outSummary').textContent,
      preset: document.querySelector('#presetSelect').value,
    })`);
    ok(c1.upHidden && !c1.ipHidden, '补帧时隐藏放大模型行', JSON.stringify(c1));
    ok(/160×90/.test(c1.summary) && /32 帧/.test(c1.summary), '补帧摘要 32 帧', c1.summary);
    ok(c1.preset === 'builtin-smoothness', '预设跟随内置补帧', c1.preset);

    // ---------- D. 另存为预设 / 删除 ----------
    await ev(`document.querySelector('#savePresetBtn').click()`);
    await sleep(150);
    ok(await ev(`!document.querySelector('#presetSaveRow').hidden`), '另存为输入行出现');
    await ev(`(() => { const i = document.querySelector('#presetNameInput'); i.value = '我的补帧'; i.dispatchEvent(new Event('input', {bubbles:true})); })()`);
    await ev(`document.querySelector('#presetSaveConfirm').click()`);
    await waitFor(`[...document.querySelector('#presetSelect').options].some(o => o.textContent.includes('我的补帧'))`, 5000, 'user preset option');
    ok(true, '用户预设已加入列表');
    await ev(`document.querySelector('#deletePresetBtn').click()`);
    await sleep(250);
    const afterDel = await ev(`[...document.querySelector('#presetSelect').options].map(o=>o.textContent)`);
    ok(!afterDel.some(t => t.includes('我的补帧')), '用户预设可删除', JSON.stringify(afterDel));
    await ev(`document.querySelector('.card[data-card="smoothness"]').click()`);
    await sleep(150);

    // ---------- E. 开始补帧 ----------
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing screen');
    const stage1 = await ev(`document.querySelector('#procStage').textContent`);
    ok(/补帧|准备|保存/.test(stage1), '处理中阶段文案', stage1);
    await waitFor(`parseInt(document.querySelector('#procPct').textContent, 10) > 0`, 15000, 'progress > 0');
    const preview = await ev(`window.__TAURI__.core.invoke('preview_frame', { path: ${JSON.stringify(VIDEO.replace(/\\/g, '/'))}, time: 0.1, maxWidth: 480 })`);
    ok(/^data:image\/jpeg;base64,/.test(preview), '按时间抽帧可用（画面预览）', preview.slice(0, 30));
    await sleep(1600);
    await shot('03-processing');
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 90000, 'done screen (smooth)');
    await waitFor(READY_VIDEO, 15000, 'compare player (smooth)');
    await sleep(300);
    const done1 = await ev(`({
      sub: document.querySelector('#doneSub').textContent,
      title: document.querySelector('#doneSub').title,
      titleText: document.querySelector('#doneTitle').textContent,
      loading: document.querySelector('#compareLoading').classList.contains('is-hidden'),
      mode: document.querySelector('#compare').classList.contains('is-frames') ? 'frames' : 'video',
      barHidden: document.querySelector('#cmpBar').hidden,
      time: document.querySelector('#cmpTime').textContent,
      afterDur: document.querySelector('#cmpAfterVideo').duration,
      beforeDur: document.querySelector('#cmpBeforeVideo').duration,
      recent: document.querySelectorAll('#recentList .recent-item').length,
      recentThumb: (document.querySelector('#recentList .recent-thumb img')?.src || '').slice(0, 23),
      recentHidden: document.querySelector('#recentSection').hidden,
    })`);
    ok(/tiny_smooth\.mp4/.test(done1.sub) && /32 帧/.test(done1.sub), '完成页输出信息', done1.sub);
    ok(/显卡加速/.test(done1.sub), '完成页标注显卡加速', done1.sub);
    ok(done1.titleText === '处理好了', '完成页标题', done1.titleText);
    ok(done1.loading && done1.mode === 'video' && !done1.barHidden, '整段视频对比播放器就绪', JSON.stringify(done1));
    ok(done1.time === '00:00.0 / 00:00.5' && done1.afterDur > 0 && done1.beforeDur > 0, '对比时间码与时长', JSON.stringify({time:done1.time, afterDur:done1.afterDur, beforeDur:done1.beforeDur}));
    ok(!done1.recentHidden && done1.recent >= 1, '最近处理有记录', JSON.stringify(done1));
    ok(done1.recentThumb.startsWith('data:image/jpeg'), '最近处理带真实缩略图', done1.recentThumb);
    await shot('04-done');
    ok(fs.existsSync(OUT_SMOOTH), '补帧输出文件存在', OUT_SMOOTH);

    // 对比播放器：拖动时间轴 / 逐帧 / 播放 / 左右拖动分界线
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
    ok(dragRes.before !== dragRes.after && /%$/.test(dragRes.pos), '分界线可左右拖动', JSON.stringify(dragRes));

    // 最近处理：点开即可整段对比，并能返回
    await ev(`document.querySelector('#recentList .recent-item').click()`);
    await waitFor(`document.querySelector('#doneTitle').textContent === '上次处理的结果'`, 5000, 'recent detail title');
    await waitFor(READY_VIDEO, 15000, 'recent compare player');
    const recentView = await ev(`({
      sub: document.querySelector('#doneSub').textContent,
      againHidden: document.querySelector('#againBtn').hidden,
      switchHidden: document.querySelector('#switchPlanBtn').hidden,
      backHidden: document.querySelector('#recentBackBtn').hidden,
      dur: document.querySelector('#cmpAfterVideo').duration,
    })`);
    ok(/tiny_smooth\.mp4/.test(recentView.sub) && recentView.againHidden && recentView.switchHidden && !recentView.backHidden,
      '最近处理条目可点开查看对比', JSON.stringify(recentView));
    ok(recentView.dur > 0, '最近处理对比播放器有时长', String(recentView.dur));
    await sleep(200);
    await shot('05-recent-compare');
    await ev(`document.querySelector('#recentBackBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded from recent');

    // ---------- F. 换个方案 → 高清放大 ----------
    await ev(`document.querySelector('#switchPlanBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded');
    await ev(`document.querySelector('.card[data-card="clarity"]').click()`);
    await sleep(200);
    const c2 = await ev(`({summary:document.querySelector('#outSummary').textContent, upHidden:document.querySelector('#upscaleRow').hidden, ipHidden:document.querySelector('#interpRow').hidden})`);
    ok(!c2.upHidden && c2.ipHidden, '放大时隐藏补帧方案行', JSON.stringify(c2));
    ok(/320×180/.test(c2.summary), '放大摘要 320×180（自动=实拍通用 2×）', c2.summary);
    await shot('05-clarity');
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing screen 2');
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 120000, 'done screen (clarity)');
    await waitFor(READY_VIDEO, 15000, 'compare player (clarity)');
    const done2 = await ev(`document.querySelector('#doneSub').textContent`);
    ok(/tiny_clear\.mp4/.test(done2) && /320×180/.test(done2), '放大完成页信息', done2);
    ok(/显卡加速/.test(done2), '放大也走显卡编码', done2);
    await sleep(300);
    await shot('06-done-clarity');
    ok(fs.existsSync(OUT_CLEAR), '放大输出文件存在', OUT_CLEAR);

    // 用 ffprobe 核对产物规格
    const probeOut = execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
      '-show_entries', 'stream=width,height,r_frame_rate,nb_frames', '-of', 'csv=p=0', OUT_CLEAR]).toString().trim();
    ok(/^320,180,16\/1,8$/.test(probeOut), '放大产物 320×180 · 16fps · 8 帧', probeOut);

    // ---------- G. 其余模型逐个跑通（放大 5 个：nomosuni-2x 已在 F 用自动跑过；补帧仅 rife-4.26，已在 E 跑过） ----------
    const smokeModel = async (card, selectSel, model, outFile, expectRe) => {
      try { fs.unlinkSync(outFile); } catch (_) {}
      await ev(`document.querySelector('#switchPlanBtn').click()`);
      await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, `back to loaded (${model})`);
      await ev(`document.querySelector('.card[data-card="${card}"]').click()`);
      await sleep(150);
      await ev(`(() => { const s = document.querySelector('${selectSel}'); s.value = ${JSON.stringify(model)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
      await sleep(200);
      const disabled = await ev(`document.querySelector('#startBtn').disabled`);
      if (disabled) {
        const hint = await ev(`(document.querySelector('#${card === 'clarity' ? 'upscale' : 'interp'}Hint').textContent || '')`);
        ok(false, `模型 ${model} 可开始`, hint);
        return;
      }
      const t0 = Date.now();
      await ev(`document.querySelector('#startBtn').click()`);
      await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 180000, `done (${model})`);
      const sub = await ev(`document.querySelector('#doneSub').textContent`);
      const ms = Date.now() - t0;
      ok(fs.existsSync(outFile) && expectRe.test(sub), `模型 ${model} 跑通`, `${ms}ms sub=${sub}`);
    };
    await smokeModel('clarity', '#clarityModel', 'span-4x-nomos8k', OUT_CLEAR, /640×360/);
    await smokeModel('clarity', '#clarityModel', 'modernspanimation-2x', OUT_CLEAR, /320×180/);
    await smokeModel('clarity', '#clarityModel', 'esrgan-x4plus-anime', OUT_CLEAR, /640×360/);
    await smokeModel('clarity', '#clarityModel', 'deh264', OUT_CLEAR, /160×90/);

    // ---------- H. 一起做（放大 + 补帧同一次跑完） ----------
    await ev(`document.querySelector('#switchPlanBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded (both)');
    await ev(`document.querySelector('.card[data-card="both"]').click()`);
    await sleep(200);
    await ev(`(() => { const s = document.querySelector('#clarityModel'); s.value = 'span-4x-nomos8k'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(150);
    await ev(`(() => { const s = document.querySelector('#interpModel'); s.value = 'rife-4.26'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(200);
    const bothSummary = await ev(`document.querySelector('#outSummary').textContent`);
    ok(/640×360/.test(bothSummary) && /32 帧/.test(bothSummary), '一起做摘要 640×360 / 32 帧', bothSummary);
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 180000, 'done (both)');
    await sleep(300);
    const bothSub = await ev(`document.querySelector('#doneSub').textContent`);
    ok(fs.existsSync(OUT_ENHANCED) && /640×360/.test(bothSub) && /32 帧/.test(bothSub) && /显卡加速/.test(bothSub), '一起做跑通', bothSub);
    const probeBoth = execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
      '-show_entries', 'stream=width,height,r_frame_rate,nb_frames', '-of', 'csv=p=0', OUT_ENHANCED]).toString().trim();
    ok(/^640,360,32\/1,16$/.test(probeBoth), '一起做产物 640×360 · 32fps · 16 帧（8 源帧 ×2）', probeBoth);

    // ---------- I. 转换前先看 2 秒效果（预览） ----------
    await ev(`document.querySelector('#switchPlanBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded (preview)');
    await ev(`document.querySelector('.card[data-card="clarity"]').click()`);
    await sleep(150);
    await ev(`(() => { const s = document.querySelector('#clarityModel'); s.value = 'deh264'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(200);
    const beforeTasks = taskCount();
    const beforeRecent = await ev(`window.__TAURI__.core.invoke('recent').then((a) => a.length)`);
    await ev(`document.querySelector('#previewBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing screen (preview)');
    const pvStage = await ev(`document.querySelector('#procStage').textContent`);
    ok(/预览/.test(pvStage), '预览处理的阶段文案', pvStage);
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 90000, 'done screen (preview)');
    await waitFor(READY_VIDEO, 15000, 'compare player (preview)');
    await sleep(250);
    const prev = await ev(`({
      title: document.querySelector('#doneTitle').textContent,
      sub: document.querySelector('#doneSub').textContent,
      previewHidden: document.querySelector('#previewActions').hidden,
      doneHidden: document.querySelector('#doneActions').hidden,
      recentHidden: document.querySelector('#recentSection').hidden,
      acceptText: document.querySelector('#previewAcceptBtn').textContent,
    })`);
    ok(prev.title === '预览效果' && /前 2 秒/.test(prev.sub) && /160×90/.test(prev.sub) && /预览不会保存/.test(prev.sub),
      '预览完成页文案', JSON.stringify(prev));
    ok(!prev.previewHidden && prev.doneHidden && prev.recentHidden && /处理整段/.test(prev.acceptText),
      '预览页显示“满意，处理整段视频”', JSON.stringify(prev));
    const previewPath = path.join(E, 'data/preview/preview.mp4');
    ok(fs.existsSync(previewPath), '预览文件已生成', previewPath);
    const previewDur = Number(execFileSync(FFPROBE, ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', previewPath]).toString().trim());
    ok(previewDur > 0 && previewDur <= 2.1, '预览时长不超过 2 秒', String(previewDur));
    const afterPreviewRecent = await ev(`window.__TAURI__.core.invoke('recent').then((a) => a.length)`);
    ok(taskCount() === beforeTasks && afterPreviewRecent === beforeRecent, '预览不写入最近处理/任务记录', `tasks ${beforeTasks} -> ${taskCount()}, recent ${beforeRecent} -> ${afterPreviewRecent}`);
    await shot('09-preview-done');

    await ev(`document.querySelector('#previewAcceptBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing screen (accept)');
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 90000, 'done screen (accept)');
    await waitFor(READY_VIDEO, 15000, 'compare player (accept)');
    const accepted = await ev(`({
      title: document.querySelector('#doneTitle').textContent,
      sub: document.querySelector('#doneSub').textContent,
      previewHidden: document.querySelector('#previewActions').hidden,
      doneHidden: document.querySelector('#doneActions').hidden,
      backHidden: document.querySelector('#recentBackBtn').hidden,
    })`);
    ok(accepted.title === '处理好了' && /tiny_clear(_\d+)?\.mp4/.test(accepted.sub) && /160×90/.test(accepted.sub)
      && accepted.previewHidden && !accepted.doneHidden && accepted.backHidden, '预览满意后处理整段并进入完成页', JSON.stringify(accepted));
    const afterAcceptRecent = await ev(`window.__TAURI__.core.invoke('recent').then((a) => a.length)`);
    ok(taskCount() === beforeTasks + 1 && afterAcceptRecent >= 1, '整段处理写入任务记录', `tasks ${beforeTasks} -> ${taskCount()}, recent ${afterAcceptRecent}`);
    const acceptName = accepted.sub.split(' · ')[0];
    const acceptPath = path.join(E, acceptName);
    ok(fs.existsSync(acceptPath), '整段处理输出文件存在', acceptPath);
    const acceptProbe = execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
      '-show_entries', 'stream=nb_frames', '-of', 'csv=p=0', acceptPath]).toString().trim();
    ok(/^8$/.test(acceptProbe), '整段处理输出了完整视频（8 帧）', acceptProbe);
    await sleep(200);
    await shot('10-accepted');

    // ---------- J. 超采样：720p + 4× 模型 自动缩到 2×（输出 2560×1440） ----------
    // 通过拖放事件提交 720p 视频（模拟用户把视频拖进窗口）
    await ev(`window.__TAURI__.event.emit('tauri://drag-drop', { type: 'drop', paths: [${JSON.stringify(VIDEO720.replace(/\\/g, '/'))}], position: { x: 10, y: 10 } })`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null && document.querySelector('#fileName').textContent === 'tiny720.mp4'`, 10000, 'open 720p video');
    await ev(`document.querySelector('.card[data-card="clarity"]').click()`);
    await sleep(150);
    await ev(`(() => { const s = document.querySelector('#clarityModel'); s.value = 'span-4x-nomos8k'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(200);
    const ss = await ev(`({
      outHidden: document.querySelector('#outScaleRow').hidden,
      scale: document.querySelector('#outScaleSelect').value,
      opts: [...document.querySelector('#outScaleSelect').options].map(o => o.value),
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
      clarity: document.querySelector('#resultClarity').textContent,
      disabled: document.querySelector('#startBtn').disabled,
    })`);
    ok(!ss.outHidden && ss.scale === 'auto' && ss.opts.join(',') === 'auto,4,2,1', '4× 模型出现输出倍率选项', JSON.stringify(ss));
    ok(/输出 2560×1440/.test(ss.hint) && /超采样/.test(ss.hint), '720p + 4× 自动超采样到 2×', JSON.stringify(ss));
    ok(/2560×1440/.test(ss.clarity) && /超采样/.test(ss.clarity) && /4× 超采样到 2×/.test(ss.summary), '卡片与摘要显示超采样', JSON.stringify({ clarity: ss.clarity, summary: ss.summary }));
    ok(!ss.disabled, '超采样方案可开始', JSON.stringify(ss));
    await shot('11-supersample-auto');

    // 强制 4× 直出：5120×2880 超出编码上限，应拦住并提示
    await ev(`(() => { const s = document.querySelector('#outScaleSelect'); s.value = '4'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(150);
    const over = await ev(`({
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
      disabled: document.querySelector('#startBtn').disabled,
      previewDisabled: document.querySelector('#previewBtn').disabled,
    })`);
    ok(over.disabled && over.previewDisabled && /5120×2880/.test(over.hint) && /超出编码上限/.test(over.hint),
      '4× 直出 5120×2880 被拦住并给出中文提示', JSON.stringify(over));

    // 手动选 2× 超采样（「先放大 4 倍再缩小 2 倍」）
    await ev(`(() => { const s = document.querySelector('#outScaleSelect'); s.value = '2'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await sleep(150);
    const forced = await ev(`({
      hint: document.querySelector('#outScaleHint').textContent,
      summary: document.querySelector('#outSummary').textContent,
      disabled: document.querySelector('#startBtn').disabled,
    })`);
    ok(!forced.disabled && /2560×1440/.test(forced.hint) && /4× 超采样到 2×/.test(forced.summary), '手动选择 2× 超采样', JSON.stringify(forced));
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing 720p');
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 180000, 'done 720p');
    await waitFor(READY_VIDEO, 15000, 'compare player 720p');
    const done720 = await ev(`document.querySelector('#doneSub').textContent`);
    ok(/tiny720_clear\.mp4/.test(done720) && /2560×1440/.test(done720), '超采样完成页 2560×1440', done720);
    ok(fs.existsSync(OUT_720), '超采样输出文件存在', OUT_720);
    const probe720 = execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
      '-show_entries', 'stream=width,height,nb_frames', '-of', 'csv=p=0', OUT_720]).toString().trim();
    ok(/^2560,1440,4$/.test(probe720), '超采样产物 2560×1440 · 4 帧（720p 4× 缩到 2×）', probe720);
    await sleep(200);
    await shot('12-supersample-done');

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
