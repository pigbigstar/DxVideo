/* ============================================================
   DxVideo · 桌面应用前端（Tauri 2，纯静态页，无打包步骤）
   v0.5：一页工作台 —— 拖动时间轴选帧 → 自动高清化这一帧 → 滑块对比 → 整段处理 → 结果对比
   ============================================================ */
(() => {
  'use strict';

  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));

  const tauri = window.__TAURI__;
  if (!tauri) {
    const t = document.getElementById('dropTitle');
    if (t) t.textContent = '请通过 DxVideo 桌面应用打开';
    return;
  }
  const { invoke } = tauri.core;
  const { listen } = tauri.event;

  /* ---------- 静态对照表（与 models/catalog.json / DESIGN.md 对齐） ---------- */
  const CARD_NAME = { clarity: '高清放大', smoothness: '补帧', both: '一起做' };
  const UPSCALE_LABELS = {
    'nomosuni-2x': '实拍通用 2× 放大',
    'span-4x-nomos8k': '实拍精修 4× 放大',
    'modernspanimation-2x': '动漫视频 2× 放大',
    'esrgan-x4plus-anime': '动漫插画 4× 放大',
    'deh264': '去压缩块 1×',
  };
  const INTERP_LABELS = {
    'rife-4.26': '流畅补帧（质量优先）',
  };
  /** H.264 硬件编码（NVENC）最大边长 4096；超出时需要超采样缩小到更低的输出倍率 */
  const MAX_OUTPUT_EDGE = 4096;
  const STAGE_LABEL = {
    preparing: '正在准备…',
    upscaling: '正在高清放大',
    interpolating: '正在补帧',
    upscaling_and_interpolating: '正在高清放大、补帧',
    finalizing: '正在保存…',
    done: '完成',
  };

  /* ---------- 应用状态 ---------- */
  const app = {
    boot: null,
    ready: false,
    screen: 'empty',
    view: 'frame',
    file: null,
    cfg: {
      card: 'both',
      upscaleModel: 'auto',
      outScale: 'auto',
      interpModel: 'auto',
      quality: 'high',
      speed: 'auto',
      outDir: '',
      presetId: 'builtin-both',
    },
    sheetOpen: false,
    big: false,
    running: false,
    paused: false,
    cancelling: false,
    lastProgress: null,
    lastRun: null,
    currentOutput: '',
  };

  /* ---------- DOM ---------- */
  const screens = $$('.screen');
  const dropzone = $('#dropzone');
  const dropTitle = $('#dropTitle');
  const fileThumb = $('#fileThumb');
  const fileNameEl = $('#fileName');
  const fileMetaEl = $('#fileMeta');
  const cards = $$('.card');
  const recNote = $('#recNote');
  const cardNote = $('#cardNote');
  const startBtn = $('#startBtn');
  const outSummary = $('#outSummary');
  const changeFileBtn = $('#changeFileBtn');
  const workspace = $('.workspace');
  const panel = $('#panel');
  const frameTip = $('#frameTip');

  const viewer = $('#viewer');
  const framePane = $('#framePane');
  const frameBox = $('#frameBox');
  const frameBefore = $('#frameBefore');
  const frameAfter = $('#frameAfter');
  const frameDivider = $('#frameDivider');
  const frameHandle = $('#frameHandle');
  const frameTagBefore = $('#frameTagBefore');
  const frameTagAfter = $('#frameTagAfter');
  const frameLoading = $('#frameLoading');
  const frameBadge = $('#frameBadge');
  const enhanceChip = $('#enhanceChip');
  const zoomFitBtn = $('#zoomFitBtn');
  const zoom1Btn = $('#zoom1Btn');
  const zoomOutBtn = $('#zoomOutBtn');
  const zoomInBtn = $('#zoomInBtn');
  const zoomPct = $('#zoomPct');
  const loupeBtn = $('#loupeBtn');
  const bigViewBtn = $('#bigViewBtn');
  const frameLoupe = $('#frameLoupe');
  const loupeBefore = $('#loupeBefore');
  const loupeAfter = $('#loupeAfter');
  const loupeZoomTag = $('#loupeZoomTag');
  const procPane = $('#procPane');
  const procBox = $('#procBox');
  const previewImg = $('#previewImg');
  const resultPane = $('#resultPane');
  const compare = $('#compare');
  const compareBefore = $('#compareBefore');
  const compareAfter = $('#compareAfter');
  const compareLoading = $('#compareLoading');
  const tagBefore = $('#tagBefore');
  const tagAfter = $('#tagAfter');
  const cmpBeforeVideo = $('#cmpBeforeVideo');
  const cmpAfterVideo = $('#cmpAfterVideo');
  const cmpBar = $('#cmpBar');
  const cmpPrevBtn = $('#cmpPrevBtn');
  const cmpNextBtn = $('#cmpNextBtn');
  const cmpPlayBtn = $('#cmpPlayBtn');
  const cmpSeek = $('#cmpSeek');
  const cmpTime = $('#cmpTime');
  const timeline = $('#timeline');
  const scrubPrevBtn = $('#scrubPrevBtn');
  const scrubNextBtn = $('#scrubNextBtn');
  const scrubSeek = $('#scrubSeek');
  const scrubTime = $('#scrubTime');
  const resultBar = $('#resultBar');
  const resultSub = $('#resultSub');
  const openFolderBtn = $('#openFolderBtn');
  const backToFrameBtn = $('#backToFrameBtn');
  const procBar = $('#procBar');
  const procStage = $('#procStage');
  const procEta = $('#procEta');
  const procPct = $('#procPct');
  const progressFill = $('#progressFill');
  const progressTrack = $('#progressTrack');
  const pauseBtn = $('#pauseBtn');
  const cancelBtn = $('#cancelBtn');
  const recentSection = $('#recentSection');
  const recentList = $('#recentList');
  const gearBtn = $('#gearBtn');
  const sheet = $('#sheet');
  const scrim = $('#scrim');
  const sheetClose = $('#sheetClose');
  const toastEl = $('#toast');

  const el = {
    upscaleRow: $('#upscaleRow'),
    outScaleRow: $('#outScaleRow'),
    interpRow: $('#interpRow'),
    upscaleHint: $('#upscaleHint'),
    outScaleSelect: $('#outScaleSelect'),
    outScaleHint: $('#outScaleHint'),
    interpHint: $('#interpHint'),
    clarityModel: $('#clarityModel'),
    interpModel: $('#interpModel'),
    qualitySeg: $('#qualitySeg'),
    speedSeg: $('#speedSeg'),
    themeSeg: $('#themeSeg'),
    outDir: $('#outDir'),
    changeDirBtn: $('#changeDirBtn'),
    resetDirBtn: $('#resetDirBtn'),
    hwInfo: $('#hwInfo'),
    presetSelect: $('#presetSelect'),
    savePresetBtn: $('#savePresetBtn'),
    deletePresetBtn: $('#deletePresetBtn'),
    presetSaveRow: $('#presetSaveRow'),
    presetNameInput: $('#presetNameInput'),
    presetSaveConfirm: $('#presetSaveConfirm'),
    presetSaveCancel: $('#presetSaveCancel'),
    modelsDir: $('#modelsDir'),
    openModelsBtn: $('#openModelsBtn'),
    copyDiagBtn: $('#copyDiagBtn'),
  };

  /* ---------- 单帧预览状态 ---------- */
  const frame = {
    idx: 0,
    total: 1,
    token: 0,
    scrubToken: 0,
    scrubTimer: 0,
    enhanceTimer: 0,
    scrubUrl: '',
    beforePath: '',
    afterPath: '',
    seq: 0,
    compare: false,
    zoom: 1,
    tx: 0,
    ty: 0,
    pxw: 0,
    loupe: false,
    loupeZ: 3,
    busy: false,
    err: '',
    dirty: false,
    info: null,
    inW: 0,
    inH: 0,
  };
  let framePos = 0.5;

  /* ---------- 小工具 ---------- */
  function fmtFps(f) {
    if (!Number.isFinite(f)) return '—';
    return Math.abs(f - Math.round(f)) < 0.01 ? String(Math.round(f)) : String(Number(f.toFixed(2)));
  }

  function fmtDuration(sec) {
    const s = Math.max(0, Math.round(sec || 0));
    if (s < 60) return s + ' 秒';
    const m = Math.floor(s / 60);
    const r = s % 60;
    if (m >= 60) return `${Math.floor(m / 60)} 小时 ${m % 60} 分`;
    return r ? `${m} 分 ${String(r).padStart(2, '0')} 秒` : `${m} 分钟`;
  }

  function fmtRemain(sec) {
    if (sec === null || sec === undefined || !Number.isFinite(sec)) return null;
    const s = Math.max(0, Math.ceil(sec));
    if (s <= 0) return '马上就好';
    if (s < 60) return s + ' 秒';
    return Math.floor(s / 60) + ' 分 ' + (s % 60) + ' 秒';
  }

  function formatRelative(unixSecs) {
    const now = Math.floor(Date.now() / 1000);
    const diff = Math.max(0, now - unixSecs);
    if (diff < 60) return '刚刚';
    if (diff < 3600) return Math.floor(diff / 60) + ' 分钟前';
    if (diff < 86400) return Math.floor(diff / 3600) + ' 小时前';
    if (diff < 172800) return '昨天';
    const d = new Date(unixSecs * 1000);
    return `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
    })[c]);
  }

  let toastTimer = 0;
  function toast(msg, ms = 2600) {
    toastEl.textContent = msg;
    toastEl.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toastEl.classList.remove('show'), ms);
  }

  function modelScale(id) {
    if (id === 'auto') {
      const models = app.boot ? app.boot.models : [];
      const auto = models.find((m) => m.kind === 'upscale' && m.id === 'nomosuni-2x' && m.ready)
        || models.find((m) => m.kind === 'upscale' && m.ready);
      return auto && auto.scale ? auto.scale : 2;
    }
    const m = (app.boot ? app.boot.models : []).find((x) => x.id === id);
    return m && m.scale ? m.scale : 2;
  }

  /** 模型倍率的所有整数分之一选项（4→[4,2,1]，2→[2,1]，1→[1]） */
  function scaleOptions(ms) {
    const out = [];
    for (let s = ms; s >= 1; s = Math.floor(s / 2)) out.push(s);
    if (!out.includes(1)) out.push(1);
    return out;
  }

  /** 自动输出倍率：放得下（最长边 ≤4096）就用模型倍率，否则逐次减半（超采样） */
  function autoOutScale(ms) {
    const f = app.file;
    let s = ms;
    while (f && s > 1 && (f.width * s > MAX_OUTPUT_EDGE || f.height * s > MAX_OUTPUT_EDGE)) {
      s = Math.floor(s / 2);
    }
    return s;
  }

  /** 当前模型倍率 ms 与最终输出倍率 eff（超采样时 eff < ms） */
  function outScaleInfo() {
    const ms = modelScale(app.cfg.upscaleModel);
    if (ms <= 1) return { ms, eff: ms, over: false };
    const opts = scaleOptions(ms);
    const pref = app.cfg.outScale;
    const eff = pref && pref !== 'auto' && opts.includes(Number(pref))
      ? Number(pref)
      : autoOutScale(ms);
    const f = app.file;
    const over = !!f && (f.width * eff > MAX_OUTPUT_EDGE || f.height * eff > MAX_OUTPUT_EDGE);
    return { ms, eff, over };
  }

  function outSize(scale) {
    const f = app.file;
    return { w: f.width * scale, h: f.height * scale };
  }

  function hasUpscale() { return app.cfg.card !== 'smoothness'; }
  function hasInterp() { return app.cfg.card !== 'clarity'; }

  function readyCount(kind) {
    return (app.boot && app.boot.models ? app.boot.models : []).filter((m) => m.kind === kind && m.ready).length;
  }

  /** 当前方案缺少哪类模型（界面提示用） */
  function missingModels() {
    const miss = [];
    if (hasUpscale() && readyCount('upscale') === 0) miss.push('放大');
    if (hasInterp() && readyCount('interp') === 0) miss.push('补帧');
    return miss;
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) { /* 换备用方案 */ }
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand('copy');
      ta.remove();
      return ok;
    } catch (_) {
      return false;
    }
  }

  const convertFileSrc = (p) => {
    const core = window.__TAURI__ && window.__TAURI__.core;
    return core && core.convertFileSrc ? core.convertFileSrc(p) : p;
  };
  function assetUrl(p) { return convertFileSrc(p); }

  function fmtClock(sec, totalSec) {
    const v = Math.max(0, sec || 0);
    const s = Math.floor(v);
    const m = Math.floor(s / 60);
    const r = s % 60;
    const h = Math.floor(m / 60);
    if (h > 0) return `${h}:${String(m % 60).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
    const mmss = `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
    // 很短的片段（<10 秒）显示到十分之一秒，逐帧对比时才看得出位置
    if (totalSec > 0 && totalSec < 10) {
      const tenth = Math.min(9, Math.floor((v - s) * 10 + 1e-6));
      return `${mmss}.${tenth}`;
    }
    return mmss;
  }

  /* ---------- 主题 ---------- */
  function applyTheme(t) {
    const dark = t === 'dark';
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    $$('button', el.themeSeg).forEach((b) => {
      const on = b.dataset.themeOption === (dark ? 'dark' : 'light');
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-checked', String(on));
    });
  }

  function initTheme() {
    let saved = '';
    try { saved = localStorage.getItem('dxvideo-theme') || localStorage.getItem('10ve-theme') || ''; } catch (_) { /* noop */ }
    if (!saved) {
      saved = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    }
    applyTheme(saved);
  }

  function setTheme(t) {
    applyTheme(t);
    try { localStorage.setItem('dxvideo-theme', t); } catch (_) { /* noop */ }
  }

  /* ---------- 屏幕切换 ---------- */
  function setScreen(name) {
    app.screen = name;
    if (name !== 'workspace') showPresetSave(false);
    screens.forEach((s) => s.classList.toggle('is-active', s.dataset.screen === name));
    if (name === 'workspace') {
      renderWorkspaceHead();
      renderAll();
    }
    if (name === 'empty') {
      closeCompare();
      resetFrameState();
      refreshRecent();
    }
  }

  function renderWorkspaceHead() {
    const f = app.file;
    if (!f) return;
    if (f.thumb) fileThumb.src = f.thumb;
    else fileThumb.removeAttribute('src');
    fileNameEl.textContent = f.name;
    fileMetaEl.textContent = f.meta;
  }

  /* ---------- 方案栏渲染 ---------- */
  function renderAll() {
    renderCards();
    renderConfig();
    renderSheet();
    rebuildPresetOptions();
  }

  function cardNoteText() {
    const f = app.file;
    if (!f) return '—';
    const info = outScaleInfo();
    const eff = info.eff;
    const o = outSize(eff);
    if (app.cfg.card === 'clarity') {
      const base = eff === 1
        ? `${f.width}×${f.height}（保持原大小）`
        : `${f.width}×${f.height} → ${o.w}×${o.h}`;
      return base + (info.ms > eff ? `（${info.ms}× 超采样）` : '');
    }
    if (app.cfg.card === 'smoothness') return `帧率 ${fmtFps(f.fps)} 帧 → ${fmtFps(f.fps * 2)} 帧`;
    return `${o.w}×${o.h} · ${fmtFps(f.fps * 2)} 帧`;
  }

  function renderCards() {
    cards.forEach((c) => {
      const on = c.dataset.card === app.cfg.card;
      c.classList.toggle('is-selected', on);
      c.setAttribute('aria-checked', String(on));
    });
    if (!app.file) return;
    const f = app.file;

    // 推荐角标与推荐说明
    const recCard = f.recommendation ? f.recommendation.card : '';
    cards.forEach((c) => {
      const badge = c.querySelector('.badge');
      if (badge) badge.hidden = c.dataset.card !== recCard;
    });
    recNote.textContent = recCard
      ? `按视频信息推荐「${CARD_NAME[recCard]}」`
      : '按视频信息推荐';

    cardNote.textContent = cardNoteText();
    outSummary.textContent = outSummaryText();
  }

  function outSummaryText() {
    const f = app.file;
    if (!f) return '';
    const up = hasUpscale();
    const ip = hasInterp();
    const info = outScaleInfo();
    const o = outSize(info.eff);
    const dims = up ? `${o.w}×${o.h}` : `${f.width}×${f.height}`;
    const ss = up && info.ms > info.eff ? ` · ${info.ms}× 超采样到 ${info.eff}×` : '';
    const fps = fmtFps(ip ? f.fps * 2 : f.fps);
    return `输出 ${dims}${ss} · ${fps} 帧 · MP4`;
  }

  function ensureOption(select, value) {
    return Array.from(select.options).some((o) => o.value === value) ? value : 'auto';
  }

  function renderConfig() {
    el.upscaleRow.hidden = !hasUpscale();
    el.interpRow.hidden = !hasInterp();
    frameTip.hidden = app.cfg.card !== 'smoothness';

    app.cfg.upscaleModel = ensureOption(el.clarityModel, app.cfg.upscaleModel);
    app.cfg.interpModel = ensureOption(el.interpModel, app.cfg.interpModel);
    el.clarityModel.value = app.cfg.upscaleModel;
    el.interpModel.value = app.cfg.interpModel;

    const f = app.file;
    const ms = modelScale(app.cfg.upscaleModel);
    const showOut = !!f && hasUpscale() && ms > 1;
    el.outScaleRow.hidden = !showOut;
    let overLimit = false;
    if (f) {
      el.upscaleHint.textContent = ms === 1
        ? `保持 ${f.width}×${f.height}，只修复画质`
        : `模型 ${ms}×`;
      el.interpHint.textContent = `${fmtFps(f.fps)} 帧 → ${fmtFps(f.fps * 2)} 帧`;
    }
    if (showOut) {
      const opts = scaleOptions(ms);
      if (app.cfg.outScale !== 'auto' && !opts.includes(Number(app.cfg.outScale))) {
        app.cfg.outScale = 'auto';
      }
      const autoEff = autoOutScale(ms);
      el.outScaleSelect.innerHTML = `<option value="auto">自动（${autoEff}×${autoEff < ms ? '，超采样' : ''}）</option>`
        + opts.map((s) => `<option value="${s}">${s === ms
          ? `${ms}× 直出`
          : `${s}× 超采样（${ms}× 放大后缩小）`}</option>`).join('');
      el.outScaleSelect.value = app.cfg.outScale;
      const info = outScaleInfo();
      const o = outSize(info.eff);
      overLimit = info.over;
      el.outScaleHint.textContent = overLimit
        ? `输出 ${o.w}×${o.h} 超出编码上限 ${MAX_OUTPUT_EDGE}，请选更低的输出倍率`
        : (info.eff < ms
          ? `输出 ${o.w}×${o.h} · ${ms}× 超采样到 ${info.eff}×（画面更干净）`
          : `输出 ${o.w}×${o.h}`);
      el.outScaleHint.title = info.eff < ms
        ? `先按 ${ms}× 放大出细节，再缩到 ${info.eff}×：边缘更干净，速度按 ${ms}× 模型计算`
        : '';
    }

    const miss = missingModels();
    if (miss.includes('放大')) el.upscaleHint.textContent = '缺少放大模型文件';
    if (miss.includes('补帧')) el.interpHint.textContent = '缺少补帧模型文件';
    startBtn.disabled = app.running || miss.length > 0 || overLimit;
    const missTitle = miss.length ? '模型文件还没放好：点右下角齿轮 → 模型文件' : '';
    const overTitle = overLimit ? `输出尺寸超过 ${MAX_OUTPUT_EDGE}，请把输出倍率改成 2× 超采样或更低` : '';
    startBtn.title = app.running
      ? '正在处理整段视频…'
      : (missTitle || overTitle || '按当前方案处理整个视频');
    startBtn.textContent = app.running ? '正在处理…' : '开始处理整段';
    if (f) outSummary.textContent = outSummaryText();
  }

  function renderSheet() {
    const c = app.cfg;
    $$('button', el.qualitySeg).forEach((b) => {
      const on = b.dataset.quality === c.quality;
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-checked', String(on));
    });
    $$('button', el.speedSeg).forEach((b) => {
      const on = b.dataset.speed === c.speed;
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-checked', String(on));
    });
    el.outDir.textContent = c.outDir || '与原视频放在一起';
    el.resetDirBtn.hidden = !c.outDir;
    el.modelsDir.textContent = (app.boot && app.boot.modelsDir) || '—';
    el.modelsDir.title = (app.boot && app.boot.modelsDir) || '';
  }

  async function resolveHardwareInfo() {
    if (!app.boot) return;
    const enc = app.boot.encoder;
    const span = el.hwInfo.querySelector('span');
    const text = `推理：${enc.inferenceLabel}\n编码：${enc.label}`;
    if (span) span.textContent = text;
    el.hwInfo.title = enc.hardware
      ? `已检测到显卡编码器：${enc.resolved}`
      : '未检测到可用的显卡编码器，将使用 CPU 编码';
  }

  /* ---------- 预设 ---------- */
  function refreshPresetId() {
    const c = app.cfg;
    const clean = c.upscaleModel === 'auto' && c.interpModel === 'auto' && c.outScale === 'auto'
      && c.quality === 'high' && c.speed === 'auto';
    c.presetId = clean ? 'builtin-' + c.card : 'custom';
  }

  function userPresetById(id) {
    return app.boot.userPresets.find((p) => p.id === id);
  }

  function rebuildPresetOptions() {
    const sel = el.presetSelect;
    const list = app.boot.builtinPresets.map((p) => ({ id: p.id, name: `${p.name}（内置）` }));
    if (app.cfg.presetId === 'custom') list.push({ id: 'custom', name: '自定义设置' });
    app.boot.userPresets.forEach((p) => list.push({ id: p.id, name: p.name }));
    sel.innerHTML = '';
    list.forEach((o) => {
      const op = document.createElement('option');
      op.value = o.id;
      op.textContent = o.name;
      sel.appendChild(op);
    });
    sel.value = app.cfg.presetId;
    const isUser = !!userPresetById(app.cfg.presetId);
    el.deletePresetBtn.hidden = !isUser;
  }

  /** 方案变化后：在帧视图里自动重算这一帧；在结果视图里先记下，返回预览时再算 */
  function onCfgAffectsPreview() {
    if (app.running || app.screen !== 'workspace' || !app.file) return;
    if (app.view === 'frame') scheduleEnhance(140);
    else if (app.view === 'result') frame.dirty = true;
  }

  function selectCard(card) {
    if (app.cfg.card === card) return;
    app.cfg.card = card;
    refreshPresetId();
    renderAll();
    onCfgAffectsPreview();
  }

  function changeCfg(patch) {
    Object.assign(app.cfg, patch);
    refreshPresetId();
    renderAll();
  }

  function showPresetSave(show) {
    el.presetSaveRow.hidden = !show;
    if (show) {
      el.presetNameInput.value = '';
      el.presetNameInput.classList.remove('is-error');
      el.presetNameInput.placeholder = '给预设起个名字';
      el.presetNameInput.focus({ preventScroll: true });
    }
  }

  async function savePreset() {
    const input = el.presetNameInput;
    const name = input.value.trim();
    const builtinNames = app.boot.builtinPresets.map((p) => p.name);
    const taken = builtinNames.includes(name) || app.boot.userPresets.some((p) => p.name === name);
    if (!name || taken) {
      input.classList.add('is-error');
      input.value = '';
      input.placeholder = !name ? '先起个名字' : '已经有同名的预设了';
      input.focus({ preventScroll: true });
      return;
    }
    try {
      const list = await invoke('save_preset', {
        req: {
          name,
          card: app.cfg.card,
          upscaleModel: app.cfg.upscaleModel,
          interpModel: app.cfg.interpModel,
          quality: app.cfg.quality,
          speed: app.cfg.speed,
        },
      });
      app.boot.userPresets = list;
      const saved = list.find((p) => p.name === name);
      if (saved) app.cfg.presetId = saved.id;
      showPresetSave(false);
      renderAll();
      toast(`已保存为预设「${name}」`);
    } catch (e) {
      const msg = String(e);
      if (msg.includes('同名')) {
        input.classList.add('is-error');
        input.value = '';
        input.placeholder = '已经有同名的预设了';
        input.focus({ preventScroll: true });
      } else {
        toast(msg, 3600);
      }
    }
  }

  async function deletePreset() {
    const id = app.cfg.presetId;
    const p = userPresetById(id);
    if (!p) return;
    try {
      app.boot.userPresets = await invoke('delete_preset', { id });
      refreshPresetId();
      renderAll();
      toast(`已删除预设「${p.name}」`);
    } catch (e) {
      toast(String(e), 3200);
    }
  }

  /* ---------- 文件选择 / 探测 ---------- */
  async function pickVideo() {
    if (app.running) { toast('正在处理中，结束或取消后再换视频。'); return; }
    try {
      const path = await invoke('pick_video');
      if (path) openFile(path);
    } catch (e) {
      toast(String(e));
    }
  }

  function initialFrameIdx(v) {
    const fps = v.fps > 0 ? v.fps : 30;
    const total = Math.max(1, Math.round(v.durationSecs * fps));
    const t = Math.min(1.0, v.durationSecs * 0.1);
    return Math.max(0, Math.min(total - 1, Math.round(t * fps)));
  }

  async function openFile(path) {
    if (!path) return;
    if (app.running) { toast('正在处理中，结束或取消后再换视频。'); return; }
    if (app.screen === 'empty') {
      dropzone.disabled = true;
      dropTitle.textContent = '正在读取视频…';
    }
    try {
      const v = await invoke('probe_video', { path });
      app.file = v;
      app.cfg.card = v.recommendation && v.recommendation.card ? v.recommendation.card : 'both';
      app.cfg.upscaleModel = 'auto';
      app.cfg.outScale = 'auto';
      app.cfg.interpModel = 'auto';
      refreshPresetId();
      resetFrameState();
      frame.total = Math.max(1, Math.round(v.durationSecs * (v.fps > 0 ? v.fps : 30)));
      setFrameIdx(initialFrameIdx(v));
      setFrameAspect(v.width, v.height, v.width);
      procBox.style.setProperty('--ar', String(v.width / Math.max(1, v.height)));
      app.view = 'frame';
      setScreen('workspace');
      showFrameView();
      scheduleScrubPreview(0);
    } catch (e) {
      toast(String(e), 3600);
    } finally {
      dropzone.disabled = false;
      dropTitle.textContent = '把视频拖到这里';
    }
  }

  /* ============================================================
     单帧视图：选帧 → 自动高清化 → 滑块对比
     ============================================================ */
  function frameTime(idx = frame.idx) {
    const f = app.file;
    if (!f) return 0;
    const fps = f.fps > 0 ? f.fps : 30;
    return Math.max(0, idx) / fps;
  }

  function resetFrameState() {
    frame.token++;
    frame.scrubToken++;
    clearTimeout(frame.scrubTimer);
    clearTimeout(frame.enhanceTimer);
    frame.idx = 0;
    frame.total = 1;
    frame.beforePath = '';
    frame.afterPath = '';
    frame.scrubUrl = '';
    frame.seq = 0;
    frame.compare = false;
    frame.busy = false;
    frame.err = '';
    frame.dirty = false;
    frame.info = null;
    frame.inW = 0;
    frame.inH = 0;
    framePos = 0.5;
    enhanceChip.hidden = true;
    enhanceChip.textContent = '';
    enhanceChip.classList.remove('is-busy');
    frameBox.classList.remove('is-compare');
    frameBox.style.setProperty('--pos', '50%');
    frameBox.setAttribute('aria-valuenow', '50');
    frameDivider.hidden = true;
    frameHandle.hidden = true;
    frameTagAfter.hidden = true;
    frameAfter.hidden = true;
    frameAfter.removeAttribute('src');
    frameBefore.removeAttribute('src');
    frameLoading.textContent = '正在读取画面…';
    frameLoading.classList.remove('is-error', 'is-hidden');
    frame.zoom = 1;
    frame.tx = 0;
    frame.ty = 0;
    frame.pxw = 0;
    frame.loupe = false;
    frame.loupeZ = 3;
    frameBox.classList.remove('is-panning', 'is-near-divider');
    setBig(false);
    setLoupe(false);
    resetFrameZoom();
  }

  function setFrameIdx(idx) {
    frame.idx = Math.max(0, Math.min(frame.total - 1, Math.round(idx)));
    scrubSeek.max = String(Math.max(0, frame.total - 1));
    scrubSeek.value = String(frame.idx);
    renderFrameMeta();
  }

  function renderFrameMeta() {
    const f = app.file;
    if (!f) return;
    const dur = f.durationSecs || 0;
    const t = frameTime();
    frameBadge.textContent = `第 ${frame.idx + 1} / ${frame.total} 帧 · ${fmtClock(t, dur)}`;
    scrubTime.textContent = `${fmtClock(t, dur)} / ${fmtClock(dur, dur)}`;
    let chip = '';
    if (frame.busy) {
      chip = '正在高清化这一帧…';
    } else if (frame.compare && frame.info) {
      const r = frame.info;
      const ss = r.modelScale > r.outScale ? ` · ${r.modelScale}× 超采样到 ${r.outScale}×` : '';
      const secs = r.elapsedMs < 1000 ? (r.elapsedMs / 1000).toFixed(2) : (r.elapsedMs / 1000).toFixed(1);
      chip = `${r.outWidth}×${r.outHeight}${ss} · ${secs} 秒`;
    } else if (frame.info) {
      chip = `原片 ${frame.inW}×${frame.inH}`;
    }
    enhanceChip.textContent = chip;
    enhanceChip.hidden = !chip;
    enhanceChip.classList.toggle('is-busy', frame.busy);
  }

  function setFrameAspect(w, h, outW) {
    if (!(w > 0 && h > 0)) return;
    frame.pxw = Math.max(1, Math.round(outW || w));
    frameBox.style.setProperty('--ar', String(w / h));
    frameBox.style.setProperty('--pxw', `${frame.pxw}px`);
    clampFramePan();
    applyFrameTransform();
  }

  function setResultAspect(w, h) {
    if (!(w > 0 && h > 0)) return;
    compare.style.setProperty('--ar', String(w / h));
    compare.style.setProperty('--pxw', `${Math.round(w)}px`);
  }

  function showFrameLoading(text, isError) {
    frameLoading.textContent = text;
    frameLoading.classList.toggle('is-error', !!isError);
    frameLoading.classList.remove('is-hidden');
  }

  function hideFrameLoading() {
    frameLoading.classList.add('is-hidden');
    frameLoading.classList.remove('is-error');
  }

  function setFramePos(p) {
    framePos = Math.max(0, Math.min(1, p));
    frameBox.style.setProperty('--pos', (framePos * 100).toFixed(2) + '%');
    frameBox.setAttribute('aria-valuenow', String(Math.round(framePos * 100)));
  }

  /* ---------- 放大查看：滚轮缩放 / 拖动平移 / 1:1 / 放大镜 / 大图模式 ---------- */
  const ZOOM_MAX = 8;

  function frameBoxSize() {
    const r = frameBox.getBoundingClientRect();
    return { W: r.width, H: r.height };
  }

  /** 1:1 时需要的缩放倍率（按处理后像素宽） */
  function oneToOneK() {
    const { W } = frameBoxSize();
    return W > 0 && frame.pxw > 0 ? frame.pxw / W : 1;
  }

  function zoomMinK() {
    const { W } = frameBoxSize();
    if (!(W > 0) || !(frame.pxw > 0)) return 1;
    return Math.min(1, frame.pxw / W);
  }

  function clampFramePan() {
    const { W, H } = frameBoxSize();
    if (!(W > 0 && H > 0)) return;
    const k = frame.zoom;
    if (k < 0.999) {
      // 1:1 查看小图时画面比舞台小：居中显示
      frame.tx = (W - W * k) / 2;
      frame.ty = (H - H * k) / 2;
      return;
    }
    if (k <= 1.001) {
      frame.zoom = 1;
      frame.tx = 0;
      frame.ty = 0;
      return;
    }
    frame.tx = Math.min(0, Math.max(W - W * k, frame.tx));
    frame.ty = Math.min(0, Math.max(H - H * k, frame.ty));
  }

  function applyFrameTransform() {
    frameBox.style.setProperty('--k', String(frame.zoom));
    frameBox.style.setProperty('--tx', `${frame.tx}px`);
    frameBox.style.setProperty('--ty', `${frame.ty}px`);
    const zoomed = frame.zoom > 1.001;
    frameBox.classList.toggle('is-zoomed', zoomed);
    if (!zoomed) frameBox.classList.remove('is-near-divider', 'is-panning');
    zoomPct.textContent = `${Math.round(frame.zoom * 100)}%`;
    const k1 = oneToOneK();
    const fit = Math.abs(frame.zoom - 1) < 0.005;
    const one = k1 > 0 && Math.abs(frame.zoom - k1) < 0.012;
    zoomFitBtn.classList.toggle('is-on', fit);
    zoom1Btn.classList.toggle('is-on', one);
    zoomFitBtn.setAttribute('aria-pressed', String(fit));
    zoom1Btn.setAttribute('aria-pressed', String(one));
  }

  /** 以舞台内某点（anchor，像素坐标）为锚点缩放到 k 倍；不传 anchor 时以舞台中心为锚点 */
  function setFrameZoom(k, anchor) {
    const { W, H } = frameBoxSize();
    if (!(W > 0 && H > 0)) return;
    const k0 = frame.zoom || 1;
    const k2 = Math.max(zoomMinK(), Math.min(ZOOM_MAX, k));
    const ax = anchor ? anchor.x : W / 2;
    const ay = anchor ? anchor.y : H / 2;
    const tx = ax - (ax - frame.tx) * (k2 / k0);
    const ty = ay - (ay - frame.ty) * (k2 / k0);
    frame.zoom = k2;
    frame.tx = tx;
    frame.ty = ty;
    clampFramePan();
    applyFrameTransform();
  }

  function zoomToFit() {
    frame.zoom = 1;
    frame.tx = 0;
    frame.ty = 0;
    applyFrameTransform();
  }

  function zoomToOne() {
    const { W, H } = frameBoxSize();
    if (!(W > 0 && H > 0)) return;
    const k = Math.max(zoomMinK(), Math.min(ZOOM_MAX, oneToOneK()));
    frame.zoom = k;
    frame.tx = (W - W * k) / 2;
    frame.ty = (H - H * k) / 2;
    clampFramePan();
    applyFrameTransform();
  }

  function resetFrameZoom() {
    frame.zoom = 1;
    frame.tx = 0;
    frame.ty = 0;
    applyFrameTransform();
  }

  function setBig(on) {
    app.big = !!on;
    workspace.classList.toggle('is-big', app.big);
    bigViewBtn.classList.toggle('is-on', app.big);
    bigViewBtn.setAttribute('aria-pressed', String(app.big));
    requestAnimationFrame(() => {
      if (app.view !== 'frame') return;
      clampFramePan();
      applyFrameTransform();
    });
  }

  function setLoupe(on) {
    frame.loupe = !!on;
    loupeBtn.classList.toggle('is-on', frame.loupe);
    loupeBtn.setAttribute('aria-pressed', String(frame.loupe));
    if (!frame.loupe) frameLoupe.classList.remove('is-off');
    syncLoupeImages();
  }

  function syncLoupeImages() {
    const show = frame.loupe && frame.compare && !!frame.beforePath && !!frame.afterPath && app.view === 'frame';
    frameLoupe.hidden = !show;
    if (!show) return;
    const stamp = `?v=${frame.seq}`;
    loupeBefore.style.backgroundImage = `url("${assetUrl(frame.beforePath)}${stamp}")`;
    loupeAfter.style.backgroundImage = `url("${assetUrl(frame.afterPath)}${stamp}")`;
    loupeZoomTag.textContent = `${frame.loupeZ}×`;
  }

  /** 鼠标在舞台上移动时更新放大镜（显示光标处局部；左半原片 / 右半处理后） */
  function updateLoupe(clientX, clientY) {
    if (!frame.loupe || !frame.compare || frameLoupe.hidden) return;
    const r = frameBox.getBoundingClientRect();
    const W = r.width;
    const H = r.height;
    if (!(W > 0 && H > 0)) return;
    const px = clientX - r.left;
    const py = clientY - r.top;
    if (px < 0 || py < 0 || px > W || py > H) {
      frameLoupe.classList.add('is-off');
      return;
    }
    frameLoupe.classList.remove('is-off');
    const lw = frameLoupe.offsetWidth || 216;
    const lh = frameLoupe.offsetHeight || 156;
    const z = frame.loupeZ;
    // 光标处的内容坐标（相对「适应」舞台的像素）；放大镜按 主缩放 × 放大镜倍率 显示
    const cx = (px - frame.tx) / frame.zoom;
    const cy = (py - frame.ty) / frame.zoom;
    const bgW = W * frame.zoom * z;
    const bgH = H * frame.zoom * z;
    const bgX = -(cx * frame.zoom * z - lw / 2);
    const bgY = -(cy * frame.zoom * z - lh / 2);
    const bgSize = `${bgW}px ${bgH}px`;
    const bgPos = `${bgX}px ${bgY}px`;
    loupeBefore.style.backgroundSize = bgSize;
    loupeAfter.style.backgroundSize = bgSize;
    loupeBefore.style.backgroundPosition = bgPos;
    loupeAfter.style.backgroundPosition = bgPos;
    // 浮窗位置：优先在光标右下，靠近边缘时翻到另一侧，并限制在舞台内
    let lx = px + 22;
    let ly = py + 22;
    if (lx + lw > W - 8) lx = px - 22 - lw;
    if (ly + lh > H - 8) ly = py - 22 - lh;
    lx = Math.max(8, Math.min(W - lw - 8, lx));
    ly = Math.max(8, Math.min(H - lh - 8, ly));
    frameLoupe.style.transform = `translate(${Math.round(lx)}px, ${Math.round(ly)}px)`;
  }

  /** 把当前原片/结果路径同步到画面元素上（原片与处理后都不加任何滤镜） */
  function applyFrameImages() {
    const hasAfter = frame.compare && !!frame.afterPath && !!frame.beforePath;
    const beforeUrl = frame.beforePath
      ? `${assetUrl(frame.beforePath)}?v=${frame.seq}`
      : frame.scrubUrl;
    if (beforeUrl && frameBefore.getAttribute('src') !== beforeUrl) frameBefore.src = beforeUrl;
    if (hasAfter) {
      const afterUrl = `${assetUrl(frame.afterPath)}?v=${frame.seq}`;
      if (frameAfter.getAttribute('src') !== afterUrl) frameAfter.src = afterUrl;
      frameAfter.hidden = false;
    } else {
      frameAfter.hidden = true;
      frameAfter.removeAttribute('src');
    }
    frameBox.classList.toggle('is-compare', hasAfter);
    frameDivider.hidden = !hasAfter;
    frameHandle.hidden = !hasAfter;
    frameTagAfter.hidden = !hasAfter;
    applyFrameTransform();
    syncLoupeImages();
  }

  function scheduleScrubPreview(delay = 60) {
    clearTimeout(frame.scrubTimer);
    const token = ++frame.scrubToken;
    frame.scrubTimer = setTimeout(async () => {
      if (!app.file || app.running || app.view !== 'frame') return;
      try {
        const url = await invoke('preview_frame', { path: app.file.path, time: frameTime(), maxWidth: 960 });
        if (token !== frame.scrubToken || app.view !== 'frame') return;
        frame.scrubUrl = url;
        frameBefore.src = url;
      } catch (_) { /* 速览失败不影响高清化 */ }
    }, delay);
  }

  function scheduleEnhance(delay = 80) {
    clearTimeout(frame.enhanceTimer);
    frame.enhanceTimer = setTimeout(doEnhance, Math.max(0, delay));
  }

  function waitImg(url) {
    return new Promise((resolve) => {
      if (!url) { resolve(); return; }
      const im = new Image();
      const timer = setTimeout(resolve, 4000);
      im.onload = () => { clearTimeout(timer); resolve(); };
      im.onerror = () => { clearTimeout(timer); resolve(); };
      im.src = url;
    });
  }

  async function doEnhance() {
    if (!app.file || app.running || app.screen !== 'workspace') return;
    const token = ++frame.token;
    // 高清化开始后不再让低清速览覆盖画面（否则原片会被缩小的 JPEG 顶掉）
    clearTimeout(frame.scrubTimer);
    frame.scrubToken++;
    const f = app.file;
    const up = hasUpscale();
    const info = outScaleInfo();
    if (up && info.over) {
      const o = outSize(info.eff);
      frame.busy = false;
      frame.err = `输出尺寸 ${o.w}×${o.h} 超出编码上限 ${MAX_OUTPUT_EDGE}，请选更低的输出倍率`;
      frame.compare = false;
      frame.afterPath = '';
      applyFrameImages();
      renderFrameMeta();
      showFrameLoading(frame.err, true);
      return;
    }
    frame.busy = true;
    frame.err = '';
    renderFrameMeta();
    showFrameLoading(up ? '正在高清化这一帧…' : '正在读取这一帧…');
    try {
      const res = await invoke('enhance_frame', {
        req: {
          input: f.path,
          time: frameTime(),
          upscaleModel: up ? app.cfg.upscaleModel : null,
          outScale: up && info.ms > 1 && info.eff !== info.ms ? info.eff : null,
        },
      });
      if (token !== frame.token) return;
      frame.busy = false;
      frame.err = '';
      frame.dirty = false;
      frame.info = res;
      frame.inW = res.inWidth;
      frame.inH = res.inHeight;
      frame.seq = res.seq;
      frame.beforePath = res.beforePath;
      frame.afterPath = res.afterPath || '';
      frame.compare = !!res.afterPath;
      frame.scrubUrl = '';
      setFrameAspect(res.inWidth, res.inHeight, res.outWidth || res.inWidth);
      applyFrameImages();
      const urls = [frameBefore.getAttribute('src')];
      if (frame.compare) urls.push(frameAfter.getAttribute('src'));
      await Promise.all(urls.map(waitImg));
      if (token !== frame.token) return;
      hideFrameLoading();
      renderFrameMeta();
    } catch (e) {
      if (token !== frame.token) return;
      frame.busy = false;
      frame.err = String(e || '这一帧处理失败');
      frame.compare = false;
      frame.afterPath = '';
      applyFrameImages();
      renderFrameMeta();
      showFrameLoading(frame.err, true);
    }
  }

  function showFrameView(opts = {}) {
    if (app.view !== 'frame') closeCompare();
    app.view = 'frame';
    viewer.dataset.view = 'frame';
    framePane.hidden = false;
    procPane.hidden = true;
    resultPane.hidden = true;
    timeline.hidden = false;
    cmpBar.hidden = true;
    resultBar.hidden = true;
    procBar.hidden = true;
    renderFrameMeta();
    if (!frame.beforePath && !frame.scrubUrl) {
      if (!frame.err && !frame.busy) showFrameLoading('正在读取画面…');
    } else if (!frame.busy && !frame.err) {
      hideFrameLoading();
    } else if (frame.busy) {
      showFrameLoading('正在高清化这一帧…');
    } else if (frame.err) {
      showFrameLoading(frame.err, true);
    }
    if (frame.dirty || !frame.info) {
      frame.dirty = false;
      scheduleEnhance(40);
    }
    applyFrameTransform();
    syncLoupeImages();
  }

  function onScrubInput() {
    if (!app.file || app.running) return;
    const idx = parseInt(scrubSeek.value, 10) || 0;
    frame.idx = Math.max(0, Math.min(frame.total - 1, idx));
    frame.compare = false;
    frame.afterPath = '';
    frame.err = '';
    frame.dirty = true;
    setFramePos(0.5);
    applyFrameImages();
    renderFrameMeta();
    scheduleScrubPreview(70);
  }

  function onFrameCommit() {
    if (!app.file || app.running) return;
    const idx = parseInt(scrubSeek.value, 10) || 0;
    frame.idx = Math.max(0, Math.min(frame.total - 1, idx));
    frame.dirty = true;
    renderFrameMeta();
    scheduleEnhance(30);
  }

  function stepFrameBy(dir) {
    if (!app.file || app.running || app.view !== 'frame') return;
    setFrameIdx(frame.idx + dir);
    frame.compare = false;
    frame.afterPath = '';
    frame.err = '';
    frame.dirty = true;
    setFramePos(0.5);
    applyFrameImages();
    renderFrameMeta();
    scheduleScrubPreview(0);
    scheduleEnhance(40);
  }

  /* ============================================================
     处理中的画面预览与进度
     ============================================================ */
  let lastPreviewAt = 0;
  let previewBusy = false;

  function resetProcUI() {
    progressFill.style.width = '0%';
    progressTrack.setAttribute('aria-valuenow', '0');
    procPct.textContent = '0%';
    procStage.textContent = '正在准备…';
    procEta.textContent = '正在读取视频信息…';
    procBar.classList.remove('is-paused');
    pauseBtn.disabled = false;
    pauseBtn.dataset.mode = 'pause';
    pauseBtn.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-pause"/></svg><span>暂停</span>';
    cancelBtn.disabled = false;
    cancelBtn.textContent = '取消';
    lastPreviewAt = 0;
    previewBusy = false;
    if (app.file && app.file.thumb) previewImg.src = app.file.thumb;
    else previewImg.removeAttribute('src');
  }

  function refreshPreview(p) {
    if (!app.file || previewBusy || app.paused || app.cancelling || app.view !== 'proc') return;
    if (typeof p.fraction !== 'number' || p.fraction <= 0 || p.fraction >= 1) return;
    const now = Date.now();
    if (now - lastPreviewAt < 1200) return;
    lastPreviewAt = now;
    previewBusy = true;
    const t = Math.max(0, p.fraction * (app.file.durationSecs || 0));
    invoke('preview_frame', { path: app.file.path, time: t, maxWidth: 960 })
      .then((url) => { if (app.view === 'proc' && url) previewImg.src = url; })
      .catch(() => { /* 预览失败不影响处理 */ })
      .finally(() => { previewBusy = false; });
  }

  function updateProcUI(p) {
    if (!p) return;
    const finalizing = p.stage === 'finalizing' || p.stage === 'done';
    const paused = app.paused && !finalizing;

    if (app.cancelling) {
      procStage.textContent = '正在取消…';
    } else if (paused) {
      procStage.textContent = '已暂停';
    } else {
      procStage.textContent = STAGE_LABEL[p.stage] || '正在处理…';
    }
    procBar.classList.toggle('is-paused', paused);

    const pct = p.stage === 'done' ? 100 : Math.min(99, Math.floor((p.fraction || 0) * 100));
    progressFill.style.width = (p.stage === 'done' ? 100 : (p.fraction || 0) * 100).toFixed(2) + '%';
    progressTrack.setAttribute('aria-valuenow', String(pct));
    procPct.textContent = pct + '%';

    if (app.cancelling) {
      procEta.textContent = '正在收尾，请稍等…';
    } else if (paused) {
      procEta.textContent = '点「继续」接着处理';
    } else if (p.stage === 'done') {
      procEta.textContent = '完成了';
    } else if (finalizing) {
      procEta.textContent = '马上就好';
    } else {
      const remain = fmtRemain(p.eta_secs);
      procEta.textContent = remain ? '还剩 ' + remain : '正在估算剩余时间…';
    }

    pauseBtn.disabled = finalizing || app.cancelling;
    cancelBtn.disabled = app.cancelling;
    const mode = paused ? 'play' : 'pause';
    if (pauseBtn.dataset.mode !== mode) {
      pauseBtn.dataset.mode = mode;
      pauseBtn.innerHTML = mode === 'play'
        ? '<svg class="icon" aria-hidden="true"><use href="#i-play"/></svg><span>继续</span>'
        : '<svg class="icon" aria-hidden="true"><use href="#i-pause"/></svg><span>暂停</span>';
    }
    refreshPreview(p);
  }

  function setRunningUI(running) {
    workspace.classList.toggle('is-running', running);
    panel.classList.toggle('is-disabled', running);
    changeFileBtn.disabled = running;
    renderAll();
  }

  async function startProcessing() {
    if (!app.file || app.running) return;
    const miss = missingModels();
    if (miss.length) {
      toast(`缺少${miss.join('、')}模型文件：点右下角齿轮 → 模型文件，把文件放进去。`, 4200);
      return;
    }
    const info = outScaleInfo();
    if (info.over) {
      toast(`输出尺寸超过 ${MAX_OUTPUT_EDGE}，请先选更低的输出倍率。`, 3600);
      return;
    }
    if (app.sheetOpen) openSheet(false, { silent: true });
    showPresetSave(false);
    app.running = true;
    app.paused = false;
    app.cancelling = false;
    app.lastProgress = null;
    app.lastRun = null;
    setRunningUI(true);
    resetProcUI();

    clearTimeout(frame.enhanceTimer);
    frame.token++;
    closeCompare();
    setBig(false);

    app.view = 'proc';
    viewer.dataset.view = 'proc';
    framePane.hidden = true;
    procPane.hidden = false;
    resultPane.hidden = true;
    timeline.hidden = true;
    cmpBar.hidden = true;
    resultBar.hidden = true;
    procBar.hidden = false;

    const f = app.file;
    try {
      const res = await invoke('start_run', {
        req: {
          input: f.path,
          card: app.cfg.card,
          upscaleModel: app.cfg.upscaleModel,
          interpModel: app.cfg.interpModel,
          outScale: info.ms > 1 && info.eff !== info.ms ? info.eff : null,
          quality: app.cfg.quality,
          speed: app.cfg.speed,
          outputDir: app.cfg.outDir || null,
          presetId: app.cfg.presetId && app.cfg.presetId.startsWith('user-') ? app.cfg.presetId : null,
        },
      });
      app.currentOutput = res.outputPath;
    } catch (e) {
      app.running = false;
      setRunningUI(false);
      showFrameView();
      frame.dirty = true;
      toast(String(e), 4200);
    }
  }

  async function onPauseClick() {
    if (!app.running || app.cancelling) return;
    if (app.lastProgress && (app.lastProgress.stage === 'finalizing' || app.lastProgress.stage === 'done')) return;
    try {
      if (app.paused) {
        await invoke('resume_run');
        app.paused = false;
      } else {
        await invoke('pause_run');
        app.paused = true;
      }
    } catch (e) {
      toast(String(e));
    }
    updateProcUI(app.lastProgress || { stage: 'preparing', fraction: 0 });
  }

  async function onCancelClick() {
    if (!app.running || app.cancelling) return;
    app.cancelling = true;
    updateProcUI(app.lastProgress || { stage: 'preparing', fraction: 0 });
    try {
      await invoke('cancel_run');
    } catch (e) {
      app.cancelling = false;
      toast(String(e));
    }
  }

  /* ============================================================
     结果视图：整段视频对比播放器
     ============================================================ */
  function renderResultAspectFromVideo() {
    const vw = cmpAfterVideo.videoWidth || cmpBeforeVideo.videoWidth;
    const vh = cmpAfterVideo.videoHeight || cmpBeforeVideo.videoHeight;
    if (vw && vh) setResultAspect(vw, vh);
  }

  let comparePos = 0.5;
  function setComparePos(p) {
    comparePos = Math.max(0, Math.min(1, p));
    compare.style.setProperty('--pos', (comparePos * 100).toFixed(2) + '%');
    compare.setAttribute('aria-valuenow', String(Math.round(comparePos * 100)));
    tagBefore.style.opacity = comparePos < 0.16 ? '0' : '1';
    tagAfter.style.opacity = comparePos > 0.84 ? '0' : '1';
  }

  /* 播放器状态：video = 两个 <video> 同步播放；frames = 解码失败时回退逐帧抽图 */
  const player = {
    token: 0,
    mode: 'idle',
    opts: null,
    duration: 0,
    fps: 30,
    time: 0,
    playing: false,
    raf: 0,
    frameTimer: 0,
    firstFrameDone: false,
  };

  function renderPlayerTime(t) {
    const dur = player.duration || 0;
    player.time = Math.max(0, Math.min(dur, t));
    cmpSeek.value = dur > 0 ? String(Math.round((player.time / dur) * 1000)) : '0';
    cmpTime.textContent = `${fmtClock(player.time, dur)} / ${fmtClock(dur, dur)}`;
  }

  function updatePlayBtn() {
    cmpPlayBtn.innerHTML = player.playing
      ? '<svg class="icon" aria-hidden="true"><use href="#i-pause"/></svg>'
      : '<svg class="icon" aria-hidden="true"><use href="#i-play"/></svg>';
    cmpPlayBtn.title = player.playing ? '暂停' : '播放';
  }

  function stopVideos() {
    for (const v of [cmpBeforeVideo, cmpAfterVideo]) {
      try { v.pause(); } catch (_) { /* noop */ }
      v.removeAttribute('src');
      try { v.load(); } catch (_) { /* noop */ }
    }
  }

  function pausePlayback() {
    player.playing = false;
    cancelAnimationFrame(player.raf);
    try { cmpAfterVideo.pause(); cmpBeforeVideo.pause(); } catch (_) { /* noop */ }
    updatePlayBtn();
  }

  function waitVideoReady(video, url, timeoutMs = 3500) {
    return new Promise((resolve, reject) => {
      let done = false;
      const finish = (err) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        video.removeEventListener('loadeddata', onOk);
        video.removeEventListener('error', onErr);
        if (err) reject(err);
        else resolve();
      };
      const onOk = () => finish(null);
      const onErr = () => finish(new Error('video decode failed'));
      const timer = setTimeout(() => finish(new Error('video load timeout')), timeoutMs);
      video.addEventListener('loadeddata', onOk);
      video.addEventListener('error', onErr);
      video.muted = true;
      try { video.load(); } catch (_) { /* noop */ }
      video.src = url;
    });
  }

  async function setupVideoCompare(opts) {
    const stamp = Date.now();
    await Promise.all([
      waitVideoReady(cmpBeforeVideo, `${convertFileSrc(opts.input)}?t=${stamp}`),
      waitVideoReady(cmpAfterVideo, `${convertFileSrc(opts.output)}?t=${stamp}`),
    ]);
    const durs = [cmpBeforeVideo.duration, cmpAfterVideo.duration]
      .filter((d) => Number.isFinite(d) && d > 0);
    if (!durs.length) throw new Error('no duration');
    player.duration = Math.min(...durs);
    renderResultAspectFromVideo();
  }

  async function frameCompareAt(opts, t, token) {
    if (!player.firstFrameDone) {
      compareLoading.classList.remove('is-hidden');
      compareLoading.textContent = '正在生成对比画面…';
    }
    try {
      const imgs = await invoke('compare_images', {
        input: opts.input,
        output: opts.output,
        time: t,
        inFps: opts.inputFps || null,
        outFps: opts.fps || null,
      });
      if (token !== player.token) return;
      const stamp = Date.now();
      compareBefore.src = `${assetUrl(imgs.beforePath)}?t=${stamp}`;
      compareAfter.src = `${assetUrl(imgs.afterPath)}?t=${stamp}`;
      player.firstFrameDone = true;
      await waitImg(compareAfter.src);
      if (token !== player.token) return;
      if (compareAfter.naturalWidth && compareAfter.naturalHeight) {
        setResultAspect(compareAfter.naturalWidth, compareAfter.naturalHeight);
      }
    } catch (e) {
      if (token === player.token) {
        compareLoading.textContent = '这个位置取不到画面';
        compareLoading.classList.remove('is-hidden');
      }
      return;
    }
    if (token === player.token) compareLoading.classList.add('is-hidden');
  }

  function scheduleFrameCompare(t) {
    clearTimeout(player.frameTimer);
    const opts = player.opts;
    const token = player.token;
    if (!opts) return;
    player.frameTimer = setTimeout(() => { frameCompareAt(opts, t, token); }, 120);
  }

  function seekTo(t, silent) {
    const dur = player.duration || 0;
    const tt = Math.max(0, Math.min(dur, t));
    if (player.mode === 'video') {
      try { cmpBeforeVideo.currentTime = tt; } catch (_) { /* noop */ }
      try { cmpAfterVideo.currentTime = tt; } catch (_) { /* noop */ }
    }
    renderPlayerTime(tt);
    if (player.mode === 'frames' && !silent) scheduleFrameCompare(tt);
  }

  function stepPlayerFrame(dir) {
    if (player.mode !== 'video' && player.mode !== 'frames') return;
    if (player.playing) pausePlayback();
    const step = 1 / (player.fps || 30);
    seekTo(player.time + dir * step, false);
  }

  function togglePlay() {
    if (player.mode !== 'video') return;
    if (player.playing) { pausePlayback(); return; }
    if (player.time >= player.duration - 0.03) seekTo(0, true);
    player.playing = true;
    updatePlayBtn();
    try { cmpBeforeVideo.currentTime = player.time; cmpAfterVideo.currentTime = player.time; } catch (_) { /* noop */ }
    const p1 = cmpAfterVideo.play();
    const p2 = cmpBeforeVideo.play();
    if (p1 && p1.catch) p1.catch(() => {});
    if (p2 && p2.catch) p2.catch(() => {});
    const loop = () => {
      if (!player.playing || player.mode !== 'video') return;
      const t = cmpAfterVideo.currentTime || 0;
      if (Math.abs((cmpBeforeVideo.currentTime || 0) - t) > 0.06) {
        try { cmpBeforeVideo.currentTime = t; } catch (_) { /* noop */ }
      }
      renderPlayerTime(t);
      if (cmpAfterVideo.ended || t >= player.duration - 0.005) {
        player.playing = false;
        updatePlayBtn();
        return;
      }
      player.raf = requestAnimationFrame(loop);
    };
    player.raf = requestAnimationFrame(loop);
  }

  async function openCompare(opts) {
    const token = ++player.token;
    cancelAnimationFrame(player.raf);
    clearTimeout(player.frameTimer);
    stopVideos();
    player.mode = 'idle';
    player.playing = false;
    player.firstFrameDone = false;
    player.opts = opts;
    player.duration = opts.duration || 0;
    player.fps = opts.fps || opts.inputFps || 30;
    player.time = 0;
    compare.classList.remove('is-frames');
    compareBefore.removeAttribute('src');
    compareAfter.removeAttribute('src');
    compareLoading.textContent = '正在准备对比画面…';
    compareLoading.classList.remove('is-hidden');
    cmpBar.hidden = true;
    cmpPlayBtn.disabled = false;
    cmpPlayBtn.title = '播放';
    cmpSeek.disabled = false;
    updatePlayBtn();
    setComparePos(0.5);
    renderPlayerTime(0);

    try {
      await setupVideoCompare(opts);
      if (token !== player.token) return;
      player.mode = 'video';
      player.fps = opts.fps || opts.inputFps || 30;
      cmpBar.hidden = false;
      compareLoading.classList.add('is-hidden');
      const start = Math.min(opts.time || 0, Math.max(0, player.duration - 0.02));
      seekTo(start, true);
      return;
    } catch (e) {
      if (token !== player.token) return;
      console.warn('直接播放对比失败，回退逐帧抽取：', e);
    }
    if (token !== player.token) return;
    player.mode = 'frames';
    player.fps = opts.inputFps || 30;
    compare.classList.add('is-frames');
    cmpBar.hidden = false;
    cmpPlayBtn.disabled = true;
    cmpPlayBtn.title = '这个视频格式无法在界面里直接播放，已改为拖动时间轴逐帧对比';
    renderPlayerTime(opts.time || 0);
    await frameCompareAt(opts, opts.time || 0, token);
  }

  function closeCompare() {
    player.token++;
    cancelAnimationFrame(player.raf);
    clearTimeout(player.frameTimer);
    stopVideos();
    player.mode = 'idle';
    player.playing = false;
    player.opts = null;
    player.duration = 0;
    player.time = 0;
    cmpBar.hidden = true;
    compare.classList.remove('is-frames');
    compareBefore.removeAttribute('src');
    compareAfter.removeAttribute('src');
    compareLoading.classList.remove('is-hidden');
    compareLoading.textContent = '正在生成对比画面…';
    cmpPlayBtn.disabled = false;
    cmpSeek.disabled = false;
    updatePlayBtn();
  }

  function showResultView(run, subText, opts = {}) {
    setBig(false);
    app.view = 'result';
    viewer.dataset.view = 'result';
    framePane.hidden = true;
    procPane.hidden = true;
    resultPane.hidden = false;
    timeline.hidden = true;
    procBar.hidden = true;
    cmpBar.hidden = true;
    resultBar.hidden = false;
    resultSub.textContent = subText;
    resultSub.title = (run && run.videoEncoderLabel) || '';
    setComparePos(0.5);
    if (run && run.outputWidth && run.outputHeight) setResultAspect(run.outputWidth, run.outputHeight);
    openCompare({
      input: opts.input || (app.file && app.file.path) || '',
      output: opts.output || (run && run.outputPath) || '',
      fps: opts.fps ?? (run ? run.outputFps : 0),
      duration: opts.duration ?? (app.file ? app.file.durationSecs || 0 : 0),
      inputFps: (app.file && app.file.fps) || 30,
      time: 0,
    });
  }

  function showRunDone(run) {
    const meta = `${run.outputWidth}×${run.outputHeight} · ${fmtFps(run.outputFps)} 帧`;
    const sub = `${run.outputName} · ${meta} · 用时 ${fmtDuration(run.elapsedSecs)}${run.hardwareEncode ? ' · 显卡加速' : ''}`;
    showResultView(run, sub, { output: run.outputPath, fps: run.outputFps, duration: app.file ? app.file.durationSecs || 0 : 0 });
  }

  /* ---------- 最近处理（空状态里） ---------- */
  async function showRecentResult(it) {
    if (app.running) { toast('正在处理中，结束或取消后再换视频。'); return; }
    try {
      const v = await invoke('probe_video', { path: it.inputPath });
      app.file = v;
      app.cfg.card = v.recommendation && v.recommendation.card ? v.recommendation.card : 'both';
      app.cfg.upscaleModel = 'auto';
      app.cfg.outScale = 'auto';
      app.cfg.interpModel = 'auto';
      refreshPresetId();
      resetFrameState();
      frame.total = Math.max(1, Math.round(v.durationSecs * (v.fps > 0 ? v.fps : 30)));
      setFrameIdx(initialFrameIdx(v));
      setFrameAspect(v.width, v.height, v.width);
      procBox.style.setProperty('--ar', String(v.width / Math.max(1, v.height)));
      app.currentOutput = it.outputPath;
      app.lastRun = null;
      setScreen('workspace');
      showResultView(null, `${it.outputName} · 来自 ${it.inputName} · ${formatRelative(it.updatedAt)}`, {
        input: it.inputPath,
        output: it.outputPath,
        fps: 0,
        duration: 0,
      });
      // 后台准备这一帧，点「返回预览」时就能直接看
      scheduleScrubPreview(0);
      scheduleEnhance(0);
    } catch (e) {
      toast(String(e), 3600);
    }
  }

  async function refreshRecent() {
    try {
      const items = await invoke('recent');
      renderRecent(items);
    } catch (e) {
      console.warn(e);
    }
  }

  function renderRecent(items) {
    recentList.innerHTML = '';
    if (!items || !items.length) {
      recentSection.hidden = true;
      return;
    }
    recentSection.hidden = false;
    items.slice(0, 3).forEach((it) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'recent-item';
      btn.innerHTML = '<span class="recent-thumb"></span>'
        + '<span class="recent-text"><span class="recent-name"></span><span class="recent-meta"></span></span>'
        + '<span class="recent-side">已完成</span>';
      const thumb = btn.querySelector('.recent-thumb');
      if (it.thumb) {
        const img = document.createElement('img');
        img.src = it.thumb;
        img.alt = '';
        thumb.appendChild(img);
      } else {
        thumb.classList.add('recent-thumb-empty');
        thumb.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-film"/></svg>';
      }
      btn.querySelector('.recent-name').textContent = it.outputName;
      btn.querySelector('.recent-meta').textContent = `来自 ${it.inputName} · ${formatRelative(it.updatedAt)}`;
      btn.title = '点开对比原片与处理后';
      btn.addEventListener('click', () => showRecentResult(it));
      const go = document.createElement('button');
      go.type = 'button';
      go.className = 'recent-go';
      go.title = '打开所在文件夹';
      go.innerHTML = '<svg class="icon" aria-hidden="true"><use href="#i-folder"/></svg>打开';
      go.addEventListener('click', (e) => {
        e.stopPropagation();
        invoke('open_in_folder', { path: it.outputPath }).catch((err) => toast(String(err)));
      });
      btn.appendChild(go);
      recentList.appendChild(btn);
    });
  }

  /* ---------- 事件监听 ---------- */
  async function wireTauriEvents() {
    await listen('run-progress', (e) => {
      if (!app.running) return;
      app.lastProgress = e.payload;
      updateProcUI(e.payload);
    });
    await listen('run-done', (e) => {
      const run = e.payload;
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      setRunningUI(false);
      app.currentOutput = run.outputPath;
      showRunDone(run);
      refreshRecent();
    });
    await listen('run-error', (e) => {
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      setRunningUI(false);
      showFrameView();
      frame.dirty = true;
      scheduleEnhance(60);
      toast((e.payload && e.payload.message) || '这个视频处理失败了，换个方案试试。', 4200);
    });
    await listen('run-cancelled', () => {
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      setRunningUI(false);
      showFrameView();
      frame.dirty = true;
      scheduleEnhance(60);
      toast('已取消，没有生成文件。');
    });
  }

  /* ---------- Sheet ---------- */
  let lastFocus = null;
  function openSheet(open, opts = {}) {
    if (app.sheetOpen === open) return;
    const { silent = false } = opts;
    app.sheetOpen = open;
    sheet.classList.toggle('open', open);
    scrim.classList.toggle('open', open);
    sheet.inert = !open;
    sheet.setAttribute('aria-hidden', String(!open));
    gearBtn.setAttribute('aria-expanded', String(open));
    if (open) {
      if (!silent) {
        lastFocus = document.activeElement;
        sheetClose.focus({ preventScroll: true });
      }
    } else if (!silent) {
      const target = lastFocus && document.contains(lastFocus) ? lastFocus : gearBtn;
      target.focus({ preventScroll: true });
    }
  }

  function persistSettings(patch) {
    invoke('update_settings', { patch }).catch((e) => console.warn('save settings failed:', e));
  }

  /* ---------- 初始化与事件绑定 ---------- */
  function populateModels() {
    const models = app.boot.models || [];
    const up = models.filter((m) => m.kind === 'upscale' && m.ready);
    const ip = models.filter((m) => m.kind === 'interp' && m.ready);

    const label = (m, labels) => {
      const zh = labels[m.id] || m.name;
      return m.origName ? `${zh}（${m.origName}）` : zh;
    };
    el.clarityModel.innerHTML = '<option value="auto">自动（按画面推荐）</option>'
      + up.map((m) => `<option value="${escapeHtml(m.id)}">${escapeHtml(label(m, UPSCALE_LABELS))}</option>`).join('');
    el.interpModel.innerHTML = '<option value="auto">自动（推荐）</option>'
      + ip.map((m) => `<option value="${escapeHtml(m.id)}">${escapeHtml(label(m, INTERP_LABELS))}</option>`).join('');
  }

  function bindEvents() {
    dropzone.addEventListener('click', pickVideo);
    changeFileBtn.addEventListener('click', () => setScreen('empty'));
    startBtn.addEventListener('click', () => startProcessing());
    pauseBtn.addEventListener('click', onPauseClick);
    cancelBtn.addEventListener('click', onCancelClick);

    cards.forEach((c) => c.addEventListener('click', () => {
      if (app.running) return;
      selectCard(c.dataset.card);
    }));
    el.clarityModel.addEventListener('change', () => {
      changeCfg({ upscaleModel: el.clarityModel.value });
      onCfgAffectsPreview();
    });
    el.outScaleSelect.addEventListener('change', () => {
      changeCfg({ outScale: el.outScaleSelect.value });
      onCfgAffectsPreview();
    });
    el.interpModel.addEventListener('change', () => {
      changeCfg({ interpModel: el.interpModel.value });
      onCfgAffectsPreview();
    });

    // 时间轴：拖动时低清速览，松手后自动高清化这一帧
    scrubSeek.addEventListener('input', () => {
      if (app.view === 'frame') onScrubInput();
    });
    scrubSeek.addEventListener('change', () => {
      if (app.view === 'frame') onFrameCommit();
    });
    scrubPrevBtn.addEventListener('click', () => stepFrameBy(-1));
    scrubNextBtn.addEventListener('click', () => stepFrameBy(1));

    // 缩放 / 放大镜 / 大图
    zoomFitBtn.addEventListener('click', () => zoomToFit());
    zoom1Btn.addEventListener('click', () => zoomToOne());
    zoomOutBtn.addEventListener('click', () => setFrameZoom(frame.zoom / 1.25));
    zoomInBtn.addEventListener('click', () => setFrameZoom(frame.zoom * 1.25));
    loupeBtn.addEventListener('click', () => setLoupe(!frame.loupe));
    bigViewBtn.addEventListener('click', () => setBig(!app.big));
    window.addEventListener('resize', () => {
      if (app.view !== 'frame') return;
      clampFramePan();
      applyFrameTransform();
    });

    el.qualitySeg.addEventListener('click', (e) => {
      const b = e.target.closest('button[data-quality]');
      if (!b || b.disabled) return;
      changeCfg({ quality: b.dataset.quality });
      persistSettings({ quality: b.dataset.quality });
    });
    el.speedSeg.addEventListener('click', (e) => {
      const b = e.target.closest('button[data-speed]');
      if (!b || b.disabled) return;
      changeCfg({ speed: b.dataset.speed });
      persistSettings({ speed: b.dataset.speed });
    });
    el.themeSeg.addEventListener('click', (e) => {
      const b = e.target.closest('button[data-theme-option]');
      if (!b || b.disabled) return;
      setTheme(b.dataset.themeOption);
    });

    el.changeDirBtn.addEventListener('click', async () => {
      try {
        const dir = await invoke('pick_folder', { current: app.cfg.outDir || null });
        if (!dir) return;
        app.cfg.outDir = dir;
        renderSheet();
        persistSettings({ outputDir: dir });
      } catch (e) {
        toast(String(e));
      }
    });
    el.openModelsBtn.addEventListener('click', () => {
      const dir = app.boot && app.boot.modelsDir;
      if (dir) invoke('open_path', { path: dir }).catch((e) => toast(String(e)));
    });
    el.copyDiagBtn.addEventListener('click', async () => {
      try {
        const text = await invoke('diagnostics');
        const ok = await copyText(text);
        toast(ok ? '诊断信息已复制，可以直接发给开发者。' : '复制失败：请手动截图这个页面的信息。');
      } catch (e) {
        toast(String(e));
      }
    });
    el.resetDirBtn.addEventListener('click', () => {
      app.cfg.outDir = '';
      renderSheet();
      persistSettings({ outputDir: '' });
    });

    // 预设
    el.savePresetBtn.addEventListener('click', () => showPresetSave(true));
    el.presetSaveCancel.addEventListener('click', () => showPresetSave(false));
    el.presetSaveConfirm.addEventListener('click', savePreset);
    el.presetNameInput.addEventListener('input', () => {
      el.presetNameInput.classList.remove('is-error');
      el.presetNameInput.placeholder = '给预设起个名字';
    });
    el.presetNameInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); savePreset(); }
      else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); showPresetSave(false); }
    });
    el.deletePresetBtn.addEventListener('click', deletePreset);
    el.presetSelect.addEventListener('change', () => {
      const id = el.presetSelect.value;
      if (id === 'custom') return;
      const builtin = app.boot.builtinPresets.find((p) => p.id === id);
      if (builtin) {
        app.cfg.card = builtin.card;
        app.cfg.upscaleModel = 'auto';
        app.cfg.outScale = 'auto';
        app.cfg.interpModel = 'auto';
        app.cfg.quality = 'high';
        app.cfg.speed = 'auto';
        app.cfg.presetId = id;
        renderAll();
        onCfgAffectsPreview();
        return;
      }
      const p = userPresetById(id);
      if (p) {
        app.cfg.card = p.card;
        app.cfg.upscaleModel = p.upscaleModel || 'auto';
        app.cfg.outScale = 'auto';
        app.cfg.interpModel = p.interpModel || 'auto';
        app.cfg.quality = p.quality || 'high';
        app.cfg.speed = p.speed || 'auto';
        app.cfg.presetId = p.id;
        renderAll();
        onCfgAffectsPreview();
      }
    });

    // 结果视图按钮
    openFolderBtn.addEventListener('click', () => {
      const path = (app.lastRun && app.lastRun.outputPath) || app.currentOutput;
      if (path) invoke('open_in_folder', { path }).catch((e) => toast(String(e)));
      else toast('还没有生成文件。');
    });
    backToFrameBtn.addEventListener('click', () => {
      showFrameView();
    });

    // 整段对比播放器：播放 / 逐帧 / 时间轴
    cmpPlayBtn.addEventListener('click', togglePlay);
    cmpPrevBtn.addEventListener('click', () => stepPlayerFrame(-1));
    cmpNextBtn.addEventListener('click', () => stepPlayerFrame(1));
    cmpSeek.addEventListener('input', () => {
      if (player.playing) pausePlayback();
      const dur = player.duration || 0;
      seekTo((parseInt(cmpSeek.value, 10) / 1000) * dur, false);
    });
    // 空格键在结果视图切换播放
    document.addEventListener('keydown', (e) => {
      if (app.screen === 'workspace' && app.view === 'result' && e.key === ' '
          && !app.sheetOpen && !app.running
          && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLButtonElement)
          && !(e.target instanceof HTMLSelectElement)) {
        e.preventDefault();
        togglePlay();
      }
    });

    // 结果对比滑块（Pointer Events + 键盘）
    let dragId = null;
    const moveCompare = (clientX) => {
      const r = compare.getBoundingClientRect();
      if (r.width > 0) setComparePos((clientX - r.left) / r.width);
    };
    compare.addEventListener('pointerdown', (e) => {
      if (app.view !== 'result') return;
      dragId = e.pointerId;
      try { compare.setPointerCapture(e.pointerId); } catch (_) { /* noop */ }
      compare.classList.add('is-dragging');
      moveCompare(e.clientX);
      e.preventDefault();
    });
    compare.addEventListener('pointermove', (e) => {
      if (dragId === e.pointerId) moveCompare(e.clientX);
    });
    const endCompareDrag = (e) => {
      if (dragId !== e.pointerId) return;
      dragId = null;
      compare.classList.remove('is-dragging');
    };
    compare.addEventListener('pointerup', endCompareDrag);
    compare.addEventListener('pointercancel', endCompareDrag);
    compare.addEventListener('keydown', (e) => {
      const step = e.shiftKey ? 0.1 : 0.04;
      let handled = true;
      if (e.key === 'ArrowLeft') setComparePos(comparePos - step);
      else if (e.key === 'ArrowRight') setComparePos(comparePos + step);
      else if (e.key === 'Home') setComparePos(0);
      else if (e.key === 'End') setComparePos(1);
      else handled = false;
      if (handled) e.preventDefault();
    });

    // 单帧对比：分界线拖动 / 放大后拖动平移 / 滚轮缩放 / 放大镜 / 双击切换 1:1
    let frameDrag = null;
    const moveFrameCompare = (clientX) => {
      const r = frameBox.getBoundingClientRect();
      if (r.width > 0) setFramePos((clientX - r.left) / r.width);
    };
    const nearFrameDivider = (clientX) => {
      const r = frameBox.getBoundingClientRect();
      if (!(r.width > 0)) return false;
      return Math.abs(clientX - (r.left + framePos * r.width)) <= 14;
    };
    frameBox.addEventListener('pointerdown', (e) => {
      if (!frame.compare || app.view !== 'frame') return;
      if (typeof e.button === 'number' && e.button !== 0) return;
      const zoomed = frame.zoom > 1.001;
      const onDivider = !zoomed || nearFrameDivider(e.clientX);
      frameDrag = {
        id: e.pointerId,
        mode: onDivider ? 'divider' : 'pan',
        startX: e.clientX,
        startY: e.clientY,
        tx0: frame.tx,
        ty0: frame.ty,
      };
      try { frameBox.setPointerCapture(e.pointerId); } catch (_) { /* noop */ }
      if (onDivider) {
        frameBox.classList.add('is-dragging');
        moveFrameCompare(e.clientX);
      } else {
        frameBox.classList.add('is-panning');
      }
      e.preventDefault();
    });
    frameBox.addEventListener('pointermove', (e) => {
      if (frameDrag && frameDrag.id === e.pointerId) {
        if (frameDrag.mode === 'divider') {
          moveFrameCompare(e.clientX);
        } else {
          frame.tx = frameDrag.tx0 + (e.clientX - frameDrag.startX);
          frame.ty = frameDrag.ty0 + (e.clientY - frameDrag.startY);
          clampFramePan();
          applyFrameTransform();
        }
      } else if (frame.compare && app.view === 'frame' && frame.zoom > 1.001) {
        frameBox.classList.toggle('is-near-divider', nearFrameDivider(e.clientX));
      }
      if (frame.loupe) updateLoupe(e.clientX, e.clientY);
    });
    const endFrameDrag = (e) => {
      if (!frameDrag || frameDrag.id !== e.pointerId) return;
      frameDrag = null;
      frameBox.classList.remove('is-dragging', 'is-panning');
    };
    frameBox.addEventListener('pointerup', endFrameDrag);
    frameBox.addEventListener('pointercancel', endFrameDrag);
    frameBox.addEventListener('pointerenter', (e) => {
      if (frame.loupe) updateLoupe(e.clientX, e.clientY);
    });
    frameBox.addEventListener('pointerleave', () => {
      frameBox.classList.remove('is-near-divider');
      frameLoupe.classList.add('is-off');
    });
    frameBox.addEventListener('wheel', (e) => {
      if (app.view !== 'frame' || !app.file) return;
      e.preventDefault();
      const dir = e.deltaY < 0 ? 1 : -1;
      if (frame.loupe && frame.compare) {
        // 放大镜开启时，滚轮调放大镜倍率（不动主舞台缩放）
        frame.loupeZ = Math.max(2, Math.min(5, frame.loupeZ + dir));
        loupeZoomTag.textContent = `${frame.loupeZ}×`;
        updateLoupe(e.clientX, e.clientY);
        return;
      }
      const r = frameBox.getBoundingClientRect();
      setFrameZoom(frame.zoom * (dir > 0 ? 1.2 : 1 / 1.2), { x: e.clientX - r.left, y: e.clientY - r.top });
    }, { passive: false });
    frameBox.addEventListener('dblclick', (e) => {
      if (app.view !== 'frame') return;
      e.preventDefault();
      if (frame.zoom > 1.001 || frame.zoom < 0.999) zoomToFit();
      else zoomToOne();
    });
    frameBox.addEventListener('keydown', (e) => {
      if (app.view !== 'frame') return;
      if (e.key === '+' || e.key === '=') { setFrameZoom(frame.zoom * 1.25); e.preventDefault(); return; }
      if (e.key === '-' || e.key === '_') { setFrameZoom(frame.zoom / 1.25); e.preventDefault(); return; }
      if (e.key === '0') { zoomToFit(); e.preventDefault(); return; }
      if (!frame.compare) return;
      const step = e.shiftKey ? 0.1 : 0.04;
      let handled = true;
      if (e.key === 'ArrowLeft') setFramePos(framePos - step);
      else if (e.key === 'ArrowRight') setFramePos(framePos + step);
      else if (e.key === 'Home') setFramePos(0);
      else if (e.key === 'End') setFramePos(1);
      else handled = false;
      if (handled) e.preventDefault();
    });

    // Sheet
    gearBtn.addEventListener('click', () => openSheet(!app.sheetOpen));
    sheetClose.addEventListener('click', () => openSheet(false));
    scrim.addEventListener('click', () => openSheet(false));
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape') return;
      if (app.sheetOpen) {
        e.preventDefault();
        openSheet(false);
        return;
      }
      if (app.view !== 'frame') return;
      if (frame.loupe) {
        e.preventDefault();
        setLoupe(false);
        return;
      }
      if (app.big) {
        e.preventDefault();
        setBig(false);
        return;
      }
      if (frame.zoom > 1.001 || frame.zoom < 0.999) {
        e.preventDefault();
        zoomToFit();
      }
    });

    // 单选组方向键（卡片 / 分段控件）
    $$('[role="radiogroup"]').forEach((group) => {
      group.addEventListener('keydown', (e) => {
        const back = e.key === 'ArrowLeft' || e.key === 'ArrowUp';
        const fwd = e.key === 'ArrowRight' || e.key === 'ArrowDown';
        if (!back && !fwd) return;
        const btns = $$('[role="radio"]', group).filter((b) => !b.disabled);
        const idx = btns.indexOf(document.activeElement);
        if (idx < 0) return;
        e.preventDefault();
        const next = btns[(idx + (back ? -1 : 1) + btns.length) % btns.length];
        next.focus();
        next.click();
      });
    });

    // 阻止浏览器默认的拖放导航
    window.addEventListener('dragover', (e) => e.preventDefault());
    window.addEventListener('drop', (e) => e.preventDefault());
  }

  async function setupDragDrop() {
    try {
      const webview = tauri.webview && tauri.webview.getCurrentWebview
        ? tauri.webview.getCurrentWebview()
        : null;
      if (!webview || !webview.onDragDropEvent) return;
      await webview.onDragDropEvent((event) => {
        const p = event.payload || {};
        const type = String(p.type || '').toLowerCase();
        if (type === 'enter' || type === 'over') {
          if (app.screen === 'empty') dropzone.classList.add('is-dragging');
        } else if (type === 'leave') {
          dropzone.classList.remove('is-dragging');
        } else if (type === 'drop') {
          dropzone.classList.remove('is-dragging');
          const list = p.paths || [];
          if (list.length) openFile(list[0]);
        }
      });
    } catch (e) {
      console.warn('drag-drop event unavailable:', e);
    }
  }

  async function init() {
    initTheme();
    bindEvents();
    try {
      app.boot = await invoke('bootstrap');
    } catch (e) {
      dropTitle.textContent = '启动失败，请重新打开应用';
      toast(String(e), 4200);
      return;
    }
    populateModels();

    // 应用上次记住的设置
    const s = app.boot.settings || {};
    app.cfg.quality = s.quality || 'high';
    app.cfg.speed = s.speed || 'auto';
    app.cfg.outDir = s.outputDir || '';
    refreshPresetId();

    renderRecent(app.boot.recent || []);
    resolveHardwareInfo();
    renderAll();
    setScreen('empty');

    await wireTauriEvents();
    await setupDragDrop();
    app.ready = true;

    // 通过“打开方式”/命令行/把视频拖到图标上启动时，直接载入该视频
    if (app.boot.startupFile) openFile(app.boot.startupFile);
  }

  init();
})();
