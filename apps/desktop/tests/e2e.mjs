// 桌面应用端到端自测（可选，开发用）
//
// 做法：启动真实的 tenve-desktop.exe（带一个命令行视频），打开 WebView2 远程调试端口，
// 用 CDP 驱动界面点击并断言界面状态、生成的文件。跑一遍约 1 分钟。
//
// 用法：node apps/desktop/tests/e2e.mjs
// 可用环境变量：
//   TENVE_APP          桌面 exe 路径（默认 apps/desktop/target/release/tenve-desktop.exe）
//   TENVE_E2E_DIR      测试工作目录（默认 <系统临时目录>/10ve-e2e）
//   TENVE_MODELS_SRC   模型来源目录（默认 docs/poc/cache；也可以指 %LOCALAPPDATA%\10VE\models）
//   TENVE_RUNTIME_SRC  运行库目录（默认 docs/poc/cache/ort-runtime；或 %LOCALAPPDATA%\10VE\runtime）
//   FFMPEG             ffmpeg 可执行文件（默认 PATH 里的 ffmpeg）
//   TENVE_WV2_ARGS     附加的 WebView2 浏览器参数（默认 --no-sandbox，见下方说明）
//   TENVE_E2E_BUNDLED  设为 1 时模拟“绿色版”：不往数据目录拷模型/运行库，验证应用能从 exe 同目录找到它们
import { spawn, execFileSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import fs from 'node:fs';
import os from 'node:os';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../../..');
const E = process.env.TENVE_E2E_DIR || path.join(os.tmpdir(), '10ve-e2e');
const APP = process.env.TENVE_APP || path.join(ROOT, 'apps/desktop/target/release/tenve-desktop.exe');
const FFMPEG = process.env.FFMPEG || 'ffmpeg';
const FFPROBE = process.env.FFPROBE || 'ffprobe';
const MODELS_SRC = process.env.TENVE_MODELS_SRC || path.join(ROOT, 'docs/poc/cache');
const RUNTIME_SRC = process.env.TENVE_RUNTIME_SRC || path.join(ROOT, 'docs/poc/cache/ort-runtime');
const PORT = Number(process.env.TENVE_E2E_PORT || 9224);
/*
 * 说明：Chromium 渲染进程的沙箱在受限的自动化环境里可能起不来（界面会一片空白），
 * 所以测试里的 WebView2 默认带 --no-sandbox；正常双击启动不需要它。
 */
const WV2_ARGS = process.env.TENVE_WV2_ARGS || '--no-sandbox';
const BUNDLED = process.env.TENVE_E2E_BUNDLED === '1';

const VIDEO = path.join(E, 'tiny.mp4');
const OUT_SMOOTH = path.join(E, 'tiny_smooth.mp4');
const OUT_CLEAR = path.join(E, 'tiny_clear.mp4');
const OUT_ENHANCED = path.join(E, 'tiny_enhanced.mp4');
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
  for (const f of [OUT_SMOOTH, OUT_CLEAR, OUT_ENHANCED]) { try { fs.unlinkSync(f); } catch (_) {} }

  if (!fs.existsSync(APP)) throw new Error(`找不到桌面 exe：${APP}（先运行 bash scripts/build-desktop.sh）`);
  if (!BUNDLED) for (const [src, dst] of [
    ['esrgan_x4plus_fp16.onnx', 'data/models/esrgan_x4plus_fp16.onnx'],
    ['esrgan_x4plus_anime_fp16.onnx', 'data/models/esrgan_x4plus_anime_fp16.onnx'],
    ['span4x_fp16.onnx', 'data/models/span4x_fp16.onnx'],
    ['deh264_fp16.onnx', 'data/models/deh264_fp16.onnx'],
    ['openproteus2x_fp16.onnx', 'data/models/openproteus2x_fp16.onnx'],
    ['animejanai_sharp2x_fp16.onnx', 'data/models/animejanai_sharp2x_fp16.onnx'],
    ['drunet_fp32.onnx', 'data/models/drunet_fp32.onnx'],
    ['rife/rife426.onnx', 'data/models/rife/rife426.onnx'],
    ['rife/rife422lite.onnx', 'data/models/rife/rife422lite.onnx'],
  ]) {
    const d = path.join(E, dst);
    if (!fs.existsSync(d)) fs.copyFileSync(path.join(MODELS_SRC, src), d);
  }
  if (!BUNDLED) {
    for (const dll of ['onnxruntime.dll', 'DirectML.dll']) {
      const d = path.join(E, 'data/runtime', dll);
      if (!fs.existsSync(d)) fs.copyFileSync(path.join(RUNTIME_SRC, dll), d);
    }
    const worker = path.join(path.dirname(APP), '10ve-worker.exe');
    if (!fs.existsSync(worker)) {
      fs.copyFileSync(path.join(ROOT, 'target/release/10ve-worker.exe'), worker);
    }
  }
  if (!fs.existsSync(VIDEO)) {
    execFileSync(FFMPEG, ['-y', '-v', 'error',
      '-f', 'lavfi', '-i', 'testsrc2=size=160x90:rate=16:duration=0.5',
      '-f', 'lavfi', '-i', 'sine=frequency=440:duration=0.5',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest', VIDEO]);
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
    '10VE_DATA_DIR': path.join(E, 'data'),
  };
  if (!BUNDLED) {
    env['10VE_MODELS_DIR'] = path.join(E, 'data/models');
    env['10VE_ORT_DLL'] = path.join(E, 'data/runtime/onnxruntime.dll');
  } else {
    // 确保不走环境变量覆盖，强制应用按 exe 同目录去找模型/运行库/worker
    delete env['10VE_MODELS_DIR'];
    delete env['10VE_ORT_DLL'];
    delete env['10VE_WORKER'];
    delete env['10VE_FFMPEG'];
    delete env['10VE_FFPROBE'];
  }
  const app = spawn(APP, [VIDEO], { env, stdio: 'ignore' });
  const cleanup = () => {
    try { ws && ws.close(); } catch (_) {}
    try { app.kill(); } catch (_) {}
    try {
      if (process.platform === 'win32') execFileSync('taskkill', ['/F', '/PID', String(app.pid)], { stdio: 'ignore' });
    } catch (_) {}
    try {
      if (process.platform === 'win32') execFileSync('taskkill', ['/F', '/IM', 'tenve-desktop.exe'], { stdio: 'ignore' });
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
      r.cards = [...document.querySelectorAll('.card')].map(c => ({card:c.dataset.card, badge:!c.querySelector('.badge').hidden}));
      r.summary = document.querySelector('#outSummary').textContent;
      r.thumb = (document.querySelector('#fileThumb').src || '').slice(0, 23);
      return r;
    })()`);
    ok(boot.name === 'tiny.mp4', '文件名', boot.name);
    ok(/160×90/.test(boot.meta), '视频信息含 160×90', boot.meta);
    ok(boot.thumb.startsWith('data:image/jpeg'), '缩略图已生成', boot.thumb);
    ok(/显卡编码/.test(boot.hw) && /DirectML/.test(boot.hw), '硬件加速信息', boot.hw);
    ok(boot.upOpts.length === 8 && boot.upOpts[1] === 'realesrgan-x4plus', '放大模型列表', JSON.stringify(boot.upOpts));
    ok(boot.ipOpts.length === 3 && boot.ipOpts[1] === 'rife-4.26', '补帧方案列表', JSON.stringify(boot.ipOpts));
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
    await waitFor(`(document.querySelector('#compareBefore').src || '').startsWith('data:image') && (document.querySelector('#compareAfter').src || '').startsWith('data:image')`, 15000, 'compare images');
    await sleep(300);
    const done1 = await ev(`({
      sub: document.querySelector('#doneSub').textContent,
      title: document.querySelector('#doneSub').title,
      loading: document.querySelector('#compareLoading').classList.contains('is-hidden'),
      before: document.querySelector('#compareBefore').src.length,
      after: document.querySelector('#compareAfter').src.length,
      recent: document.querySelectorAll('#recentList .recent-item').length,
      recentThumb: (document.querySelector('#recentList .recent-thumb img')?.src || '').slice(0, 23),
      recentHidden: document.querySelector('#recentSection').hidden,
    })`);
    ok(/tiny_smooth\.mp4/.test(done1.sub) && /32 帧/.test(done1.sub), '完成页输出信息', done1.sub);
    ok(/显卡加速/.test(done1.sub), '完成页标注显卡加速', done1.sub);
    ok(done1.loading && done1.before > 1000 && done1.after > 1000, '前后对比图已加载', JSON.stringify(done1));
    ok(!done1.recentHidden && done1.recent >= 1, '最近处理有记录', JSON.stringify(done1));
    ok(done1.recentThumb.startsWith('data:image/jpeg'), '最近处理带真实缩略图', done1.recentThumb);
    await shot('04-done');
    ok(fs.existsSync(OUT_SMOOTH), '补帧输出文件存在', OUT_SMOOTH);

    // ---------- F. 换个方案 → 高清放大 ----------
    await ev(`document.querySelector('#switchPlanBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded');
    await ev(`document.querySelector('.card[data-card="clarity"]').click()`);
    await sleep(200);
    const c2 = await ev(`({summary:document.querySelector('#outSummary').textContent, upHidden:document.querySelector('#upscaleRow').hidden, ipHidden:document.querySelector('#interpRow').hidden})`);
    ok(!c2.upHidden && c2.ipHidden, '放大时隐藏补帧方案行', JSON.stringify(c2));
    ok(/640×360/.test(c2.summary), '放大摘要 640×360', c2.summary);
    await shot('05-clarity');
    await ev(`document.querySelector('#startBtn').click()`);
    await waitFor(`document.querySelector('.screen.processing.is-active') !== null`, 8000, 'processing screen 2');
    await waitFor(`document.querySelector('.screen.done.is-active') !== null`, 120000, 'done screen (clarity)');
    await waitFor(`(document.querySelector('#compareAfter').src || '').startsWith('data:image')`, 15000, 'compare images 2');
    const done2 = await ev(`document.querySelector('#doneSub').textContent`);
    ok(/tiny_clear\.mp4/.test(done2) && /640×360/.test(done2), '放大完成页信息', done2);
    ok(/显卡加速/.test(done2), '放大也走显卡编码', done2);
    await sleep(300);
    await shot('06-done-clarity');
    ok(fs.existsSync(OUT_CLEAR), '放大输出文件存在', OUT_CLEAR);

    // 用 ffprobe 核对产物规格
    const probeOut = execFileSync(FFPROBE, ['-v', 'error', '-select_streams', 'v:0',
      '-show_entries', 'stream=width,height,r_frame_rate,nb_frames', '-of', 'csv=p=0', OUT_CLEAR]).toString().trim();
    ok(/^640,360,16\/1,8$/.test(probeOut), '放大产物 640×360 · 16fps · 8 帧', probeOut);

    // ---------- G. 其余模型逐个跑通（放大 6 个 + 补帧 2 个已测，新增的都要过一遍） ----------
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
    await smokeModel('clarity', '#clarityModel', 'openproteus-2x', OUT_CLEAR, /320×180/);
    await smokeModel('clarity', '#clarityModel', 'animejanai-v3-sharp-2x', OUT_CLEAR, /320×180/);
    await smokeModel('clarity', '#clarityModel', 'deh264', OUT_CLEAR, /160×90/);
    await smokeModel('clarity', '#clarityModel', 'drunet', OUT_CLEAR, /160×90/);
    await smokeModel('smoothness', '#interpModel', 'rife-4.22-lite', OUT_SMOOTH, /32 帧/);

    // ---------- H. 一起做（放大 + 补帧同一次跑完） ----------
    await ev(`document.querySelector('#switchPlanBtn').click()`);
    await waitFor(`document.querySelector('.screen.loaded.is-active') !== null`, 5000, 'back to loaded (both)');
    await ev(`document.querySelector('.card[data-card="both"]').click()`);
    await sleep(200);
    await ev(`(() => { const s = document.querySelector('#clarityModel'); s.value = 'realesrgan-x4plus'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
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
