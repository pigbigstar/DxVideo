/* ============================================================
   DxVideo · 桌面应用前端（Tauri 2，纯静态页，无打包步骤）
   与 prototype/ 的界面稿一致，接真实引擎命令与事件。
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
  const CARD_STAGE = {
    clarity: '正在高清放大',
    smoothness: '正在补帧',
    both: '正在高清放大、补帧',
  };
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
    running: false,
    paused: false,
    cancelling: false,
    phase: 'preparing',
    lastProgress: null,
    lastRun: null,
    currentOutput: '',
    previewing: false,
    previewMode: false,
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
  const startBtn = $('#startBtn');
  const outSummary = $('#outSummary');
  const changeFileBtn = $('#changeFileBtn');
  const doneChangeFileBtn = $('#doneChangeFileBtn');
  const procScreen = $('.screen[data-screen="processing"]');
  const procStage = $('#procStage');
  const previewImg = $('#previewImg');
  const progressFill = $('#progressFill');
  const progressTrack = $('#progressTrack');
  const procEta = $('#procEta');
  const procPct = $('#procPct');
  const pauseBtn = $('#pauseBtn');
  const cancelBtn = $('#cancelBtn');
  const doneSub = $('#doneSub');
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
  const doneTitle = $('#doneTitle');
  const previewActions = $('#previewActions');
  const previewAcceptBtn = $('#previewAcceptBtn');
  const previewBackBtn = $('#previewBackBtn');
  const doneActions = $('#doneActions');
  const previewBtn = $('#previewBtn');
  const openFolderBtn = $('#openFolderBtn');
  const againBtn = $('#againBtn');
  const switchPlanBtn = $('#switchPlanBtn');
  const recentBackBtn = $('#recentBackBtn');
  const recentSection = $('#recentSection');
  const recentList = $('#recentList');
  const gearBtn = $('#gearBtn');
  const sheet = $('#sheet');
  const scrim = $('#scrim');
  const sheetClose = $('#sheetClose');
  const toastEl = $('#toast');

  const el = {
    resultClarity: $('#resultClarity'),
    resultSmooth: $('#resultSmooth'),
    resultBoth: $('#resultBoth'),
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
    if (name !== 'loaded') showPresetSave(false);
    if (name !== 'done') {
      app.previewMode = false;
      closeCompare();
    }
    screens.forEach((s) => s.classList.toggle('is-active', s.dataset.screen === name));
    if (name === 'loaded') renderLoaded();
    if (name === 'done' && app.lastRun) renderDone(app.lastRun);
  }

  function renderLoaded() {
    if (!app.file) return;
    if (app.file.thumb) fileThumb.src = app.file.thumb;
    else fileThumb.removeAttribute('src');
    fileNameEl.textContent = app.file.name;
    fileMetaEl.textContent = app.file.meta;
    renderAll();
  }

  /* ---------- 已载入页渲染 ---------- */
  function renderAll() {
    renderCards();
    renderConfig();
    renderSheet();
    rebuildPresetOptions();
  }

  function renderCards() {
    cards.forEach((c) => {
      const on = c.dataset.card === app.cfg.card;
      c.classList.toggle('is-selected', on);
      c.setAttribute('aria-checked', String(on));
    });
    if (!app.file) return;
    const f = app.file;
    const info = outScaleInfo();
    const eff = info.eff;
    const o = outSize(eff);
    const fpsOut = fmtFps(f.fps * 2);

    el.resultClarity.textContent = (eff === 1
      ? `${f.width}×${f.height}（保持原大小）`
      : `${f.width}×${f.height} → ${o.w}×${o.h}`)
      + (info.ms > eff ? `（${info.ms}× 超采样）` : '');
    el.resultSmooth.textContent = `${fmtFps(f.fps)} 帧 → ${fpsOut} 帧`;
    el.resultBoth.textContent = `${o.w}×${o.h} · ${fpsOut} 帧`;

    // 推荐角标与推荐说明
    const recCard = f.recommendation ? f.recommendation.card : '';
    cards.forEach((c) => {
      const badge = c.querySelector('.badge');
      if (badge) badge.hidden = c.dataset.card !== recCard;
    });
    recNote.textContent = recCard
      ? `按视频信息推荐「${CARD_NAME[recCard]}」`
      : '按视频信息推荐';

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
    startBtn.disabled = miss.length > 0 || overLimit;
    previewBtn.disabled = miss.length > 0 || overLimit;
    const missTitle = miss.length ? '模型文件还没放好：点右下角齿轮 → 模型文件' : '';
    const overTitle = overLimit ? `输出尺寸超过 ${MAX_OUTPUT_EDGE}，请把输出倍率改成 2× 超采样或更低` : '';
    startBtn.title = missTitle || overTitle;
    previewBtn.title = miss.length || overLimit
      ? (missTitle || overTitle)
      : '用当前模型先处理前 2 秒，满意了再处理整段';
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

  function renderHw() {
    resolveHardwareInfo();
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

  function selectCard(card) {
    if (app.cfg.card === card) return;
    app.cfg.card = card;
    refreshPresetId();
    renderAll();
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

  async function openFile(path) {
    if (!path) return;
    if (app.running) { toast('正在处理中，结束或取消后再换视频。'); return; }
    setScreen('empty');
    dropzone.disabled = true;
    dropTitle.textContent = '正在读取视频…';
    try {
      const v = await invoke('probe_video', { path });
      app.file = v;
      app.cfg.card = v.recommendation && v.recommendation.card ? v.recommendation.card : 'both';
      app.cfg.upscaleModel = 'auto';
      app.cfg.outScale = 'auto';
      app.cfg.interpModel = 'auto';
      refreshPresetId();
      setScreen('loaded');
    } catch (e) {
      toast(String(e), 3600);
    } finally {
      dropzone.disabled = false;
      dropTitle.textContent = '把视频拖到这里';
    }
  }

  /* ---------- 处理流程 ---------- */
  function resetProcUI() {
    progressFill.style.width = '0%';
    progressTrack.setAttribute('aria-valuenow', '0');
    procPct.textContent = '0%';
    procStage.textContent = app.previewing ? '正在生成预览…' : '正在准备…';
    procEta.textContent = '正在读取视频信息…';
    procScreen.classList.remove('is-paused');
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

  let lastPreviewAt = 0;
  let previewBusy = false;

  function refreshPreview(p) {
    if (!app.file || previewBusy || app.paused || app.cancelling) return;
    if (typeof p.fraction !== 'number' || p.fraction <= 0 || p.fraction >= 1) return;
    const now = Date.now();
    if (now - lastPreviewAt < 1200) return;
    lastPreviewAt = now;
    previewBusy = true;
    const t = Math.max(0, p.fraction * (app.file.durationSecs || 0));
    invoke('preview_frame', { path: app.file.path, time: t, maxWidth: 960 })
      .then((url) => { if (app.screen === 'processing' && url) previewImg.src = url; })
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
      const baseStage = STAGE_LABEL[p.stage] || CARD_STAGE[app.cfg.card] || '正在处理…';
      procStage.textContent = (app.previewing ? '预览 · ' : '') + baseStage;
    }
    procScreen.classList.toggle('is-paused', paused);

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

  async function startProcessing(preview) {
    const isPreview = preview === true;
    if (!app.file || app.running) return;
    const miss = missingModels();
    if (miss.length) {
      toast(`缺少${miss.join('、')}模型文件：点右下角齿轮 → 模型文件，把文件放进去。`, 4200);
      return;
    }
    if (app.sheetOpen) openSheet(false, { silent: true });
    showPresetSave(false);
    app.running = true;
    app.paused = false;
    app.cancelling = false;
    app.previewing = isPreview;
    app.previewMode = false;
    app.lastProgress = null;
    app.lastRun = null;
    resetProcUI();
    setScreen('processing');
    try {
      const res = await invoke('start_run', {
        req: {
          input: app.file.path,
          card: app.cfg.card,
          upscaleModel: app.cfg.upscaleModel,
          interpModel: app.cfg.interpModel,
          outScale: (() => {
            const info = outScaleInfo();
            return info.ms > 1 && info.eff !== info.ms ? info.eff : null;
          })(),
          quality: app.cfg.quality,
          speed: app.cfg.speed,
          outputDir: app.cfg.outDir || null,
          presetId: app.cfg.presetId && app.cfg.presetId.startsWith('user-') ? app.cfg.presetId : null,
          preview: isPreview,
          durationSecs: isPreview ? PREVIEW_SECS : null,
        },
      });
      app.currentOutput = res.outputPath;
    } catch (e) {
      app.running = false;
      app.previewing = false;
      setScreen('loaded');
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

  /* ---------- 完成页：整段视频对比播放器 ---------- */
  const PREVIEW_SECS = 2;
  const convertFileSrc = (p) => {
    const core = window.__TAURI__ && window.__TAURI__.core;
    return core && core.convertFileSrc ? core.convertFileSrc(p) : p;
  };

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

  function renderDone(run) {
    if (!run) return;
    const meta = `${run.outputWidth}×${run.outputHeight} · ${fmtFps(run.outputFps)} 帧`;
    doneSub.textContent = `${run.outputName} · ${meta} · 用时 ${fmtDuration(run.elapsedSecs)}${run.hardwareEncode ? ' · 显卡加速' : ''}`;
    doneSub.title = run.videoEncoderLabel || '';
    setComparePos(0.5);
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
  }

  async function frameCompareAt(opts, t, token) {
    if (!player.firstFrameDone) {
      compareLoading.classList.remove('is-hidden');
      compareLoading.textContent = '正在生成对比画面…';
    }
    try {
      const imgs = await invoke('compare_images', { input: opts.input, output: opts.output, time: t });
      if (token !== player.token) return;
      compareBefore.src = imgs.before;
      compareAfter.src = imgs.after;
      player.firstFrameDone = true;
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

  function stepFrame(dir) {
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

  function showDone(run, isPreview) {
    app.lastRun = run;
    app.previewMode = !!isPreview;
    setScreen('done');
    if (isPreview) {
      doneTitle.textContent = '预览效果';
      doneSub.textContent = `前 ${PREVIEW_SECS} 秒 · ${run.outputWidth}×${run.outputHeight} · ${fmtFps(run.outputFps)} 帧 · 预览不会保存`;
      doneSub.title = '';
      previewActions.hidden = false;
      doneActions.hidden = true;
      recentSection.hidden = true;
    } else {
      doneTitle.textContent = '处理好了';
      previewActions.hidden = true;
      doneActions.hidden = false;
      againBtn.hidden = false;
      switchPlanBtn.hidden = false;
      recentBackBtn.hidden = true;
    }
    openCompare({
      input: app.file.path,
      output: run.outputPath,
      fps: run.outputFps,
      duration: app.file.durationSecs || 0,
      inputFps: app.file.fps || 30,
      time: 0,
    });
  }

  function showRecentDone(it) {
    app.lastRun = null;
    app.previewMode = false;
    app.currentOutput = it.outputPath;
    setScreen('done');
    doneTitle.textContent = '上次处理的结果';
    doneSub.textContent = `${it.outputName} · 来自 ${it.inputName} · ${formatRelative(it.updatedAt)}`;
    doneSub.title = '';
    previewActions.hidden = true;
    doneActions.hidden = false;
    againBtn.hidden = true;
    switchPlanBtn.hidden = true;
    recentBackBtn.hidden = false;
    openCompare({
      input: it.inputPath,
      output: it.outputPath,
      fps: 0,
      duration: 0,
      inputFps: 30,
      time: 0,
    });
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
    recentSection.hidden = app.previewMode;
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
      btn.addEventListener('click', () => showRecentDone(it));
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
      const wasPreview = app.previewing;
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      app.previewing = false;
      app.currentOutput = run.outputPath;
      showDone(run, wasPreview);
      if (!wasPreview) refreshRecent();
    });
    await listen('run-error', (e) => {
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      app.previewing = false;
      setScreen('loaded');
      toast((e.payload && e.payload.message) || '这个视频处理失败了，换个方案试试。', 4200);
    });
    await listen('run-cancelled', () => {
      const wasPreview = app.previewing;
      app.running = false;
      app.paused = false;
      app.cancelling = false;
      app.previewing = false;
      setScreen('loaded');
      toast(wasPreview ? '已取消预览。' : '已取消，没有生成文件。');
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
    doneChangeFileBtn.addEventListener('click', () => setScreen('empty'));
    startBtn.addEventListener('click', () => startProcessing());
    previewBtn.addEventListener('click', () => startProcessing(true));
    previewAcceptBtn.addEventListener('click', () => startProcessing());
    previewBackBtn.addEventListener('click', () => setScreen('loaded'));
    pauseBtn.addEventListener('click', onPauseClick);
    cancelBtn.addEventListener('click', onCancelClick);

    cards.forEach((c) => c.addEventListener('click', () => selectCard(c.dataset.card)));
    el.clarityModel.addEventListener('change', () => changeCfg({ upscaleModel: el.clarityModel.value }));
    el.outScaleSelect.addEventListener('change', () => changeCfg({ outScale: el.outScaleSelect.value }));
    el.interpModel.addEventListener('change', () => changeCfg({ interpModel: el.interpModel.value }));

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
      }
    });

    // 完成页按钮
    openFolderBtn.addEventListener('click', () => {
      const path = (app.lastRun && app.lastRun.outputPath) || app.currentOutput;
      if (path) invoke('open_in_folder', { path }).catch((e) => toast(String(e)));
      else toast('还没有生成文件。');
    });
    againBtn.addEventListener('click', () => startProcessing());
    switchPlanBtn.addEventListener('click', () => setScreen('loaded'));
    recentBackBtn.addEventListener('click', () => setScreen('loaded'));

    // 对比播放器：播放 / 逐帧 / 时间轴
    cmpPlayBtn.addEventListener('click', togglePlay);
    cmpPrevBtn.addEventListener('click', () => stepFrame(-1));
    cmpNextBtn.addEventListener('click', () => stepFrame(1));
    cmpSeek.addEventListener('input', () => {
      if (player.playing) pausePlayback();
      const dur = player.duration || 0;
      seekTo((parseInt(cmpSeek.value, 10) / 1000) * dur, false);
    });
    // 空格键在完成页切换播放
    document.addEventListener('keydown', (e) => {
      if (app.screen === 'done' && e.key === ' ' && !app.sheetOpen
          && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLButtonElement)
          && !(e.target instanceof HTMLSelectElement)) {
        e.preventDefault();
        togglePlay();
      }
    });

    // 对比滑块（Pointer Events + 键盘）
    let dragId = null;
    const moveCompare = (clientX) => {
      const r = compare.getBoundingClientRect();
      if (r.width > 0) setComparePos((clientX - r.left) / r.width);
    };
    compare.addEventListener('pointerdown', (e) => {
      dragId = e.pointerId;
      try { compare.setPointerCapture(e.pointerId); } catch (_) { /* noop */ }
      compare.classList.add('is-dragging');
      moveCompare(e.clientX);
      e.preventDefault();
    });
    compare.addEventListener('pointermove', (e) => {
      if (dragId === e.pointerId) moveCompare(e.clientX);
    });
    const endDrag = (e) => {
      if (dragId !== e.pointerId) return;
      dragId = null;
      compare.classList.remove('is-dragging');
    };
    compare.addEventListener('pointerup', endDrag);
    compare.addEventListener('pointercancel', endDrag);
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

    // Sheet
    gearBtn.addEventListener('click', () => openSheet(!app.sheetOpen));
    sheetClose.addEventListener('click', () => openSheet(false));
    scrim.addEventListener('click', () => openSheet(false));
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && app.sheetOpen) {
        e.preventDefault();
        openSheet(false);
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
    renderHw();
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
