/* ============================================================
   DxVideo · 界面原型交互（P2.0 验收用）
   仅模拟状态与反馈，不接真实引擎。
   ============================================================ */
(() => {
  'use strict';

  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));

  /* ---------- 演示数据 ---------- */
  const DEMO_FILE = {
    name: '海边的小狗.mp4',
    base: '海边的小狗',
    width: 1280,
    height: 720,
    fps: 30,
    duration: '2 分 13 秒',
    recommend: 'both',
  };

  // 与 models/catalog.json 一致的友好名（不出现文件名）；scale 为模型固定倍率
  const UPSCALE_MODELS = [
    { id: 'auto', scale: 4 },                 // 自动：当前已验证方案按 4× 估算
    { id: 'realesrgan-x4plus', scale: 4 },
    { id: 'esrgan-x4plus-anime', scale: 4 },
    { id: 'openproteus-2x', scale: 2 },
    { id: 'span-4x-nomos8k', scale: 4 },
    { id: 'animejanai-v3-sharp-2x', scale: 2 },
    { id: 'deh264', scale: 1 },
    { id: 'drunet', scale: 1 },
  ];

  const CARD_STAGE = {
    clarity: '正在高清放大',
    smoothness: '正在补帧',
    both: '正在高清放大、补帧',
  };
  const CARD_SUFFIX = { clarity: '_clear', smoothness: '_smooth', both: '_enhanced' };
  const BUILTIN_PRESETS = {
    'builtin-clarity': { name: '高清放大（内置）', card: 'clarity' },
    'builtin-smoothness': { name: '补帧（内置）', card: 'smoothness' },
    'builtin-both': { name: '一起做（内置）', card: 'both' },
  };
  const PROC_TOTAL = 12000;   // 原型模拟的处理总时长（毫秒）

  /* ---------- 状态 ---------- */
  const state = {
    screen: 'empty',
    card: 'both',
    paused: false,
    progress: 0,
    file: { ...DEMO_FILE },
    settings: {
      clarityModel: 'auto',
      interpModel: 'auto',
      quality: 'high',
      speed: 'auto',
      outDir: 'D:\\Videos\\DxVideo',
    },
    presetId: 'builtin-both',
    userPresets: [],
    sheetOpen: false,
  };
  const proc = { raf: 0, start: 0, elapsed: 0, phase: 'run', saveStart: 0 };
  // 开始处理时把当时的方案固定下来，处理中/完成页都以它为准
  const run = { card: 'both', clarityModel: 'auto', interpModel: 'auto', seconds: 159 };

  /* ---------- DOM ---------- */
  const screens = $$('.screen');
  const dropzone = $('#dropzone');
  const dropTitle = $('#dropTitle');
  const fileThumb = $('#fileThumb');
  const fileNameEl = $('#fileName');
  const fileMetaEl = $('#fileMeta');
  const cards = $$('.card');
  const etaText = $('#etaText');
  const startBtn = $('#startBtn');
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
  const tagBefore = $('#tagBefore');
  const tagAfter = $('#tagAfter');
  const recentFirst = $('#recentFirst');
  const openFolderBtn = $('#openFolderBtn');
  const againBtn = $('#againBtn');
  const switchPlanBtn = $('#switchPlanBtn');
  const gearBtn = $('#gearBtn');
  const sheet = $('#sheet');
  const scrim = $('#scrim');
  const sheetClose = $('#sheetClose');
  const toastEl = $('#toast');
  const reviewBtns = $$('.review-btn');

  const el = {
    resultClarity: $('#resultClarity'),
    resultSmooth: $('#resultSmooth'),
    resultBoth: $('#resultBoth'),
    upscaleRow: $('#upscaleRow'),
    interpRow: $('#interpRow'),
    upscaleHint: $('#upscaleHint'),
    interpHint: $('#interpHint'),
    clarityModel: $('#clarityModel'),
    interpModel: $('#interpModel'),
    qualitySeg: $('#qualitySeg'),
    speedSeg: $('#speedSeg'),
    outDir: $('#outDir'),
    changeDirBtn: $('#changeDirBtn'),
    presetSelect: $('#presetSelect'),
    savePresetBtn: $('#savePresetBtn'),
    deletePresetBtn: $('#deletePresetBtn'),
    presetSaveRow: $('#presetSaveRow'),
    presetNameInput: $('#presetNameInput'),
    presetSaveConfirm: $('#presetSaveConfirm'),
    presetSaveCancel: $('#presetSaveCancel'),
  };

  /* ---------- 小工具 ---------- */
  function modelScale(id) {
    const m = UPSCALE_MODELS.find((x) => x.id === id);
    return m ? m.scale : 4;
  }

  function outSize(scale) {
    return { w: state.file.width * scale, h: state.file.height * scale };
  }

  function hasUpscale() { return state.card !== 'smoothness'; }
  function hasInterp() { return state.card !== 'clarity'; }

  function fmtDuration(sec) {
    const s = Math.max(0, Math.round(sec));
    if (s < 60) return s + ' 秒';
    const m = Math.floor(s / 60);
    const r = s % 60;
    return r ? `${m} 分 ${String(r).padStart(2, '0')} 秒` : `${m} 分钟`;
  }

  // 演示用的耗时估算：随处理方式、放大倍率、补帧方案变化
  function etaSeconds(card, clarityModel, interpModel) {
    const scale = modelScale(clarityModel);
    const upFactor = scale === 4 ? 1 : scale === 2 ? 0.55 : 0.35;
    const up = 125 * upFactor;
    const ip = interpModel === 'rife-4.22-lite' ? 34 : 48;
    if (card === 'clarity') return Math.round(up);
    if (card === 'smoothness') return Math.round(ip);
    return Math.round(up + ip - 14);
  }

  /* ---------- 轻提示 ---------- */
  let toastTimer = 0;
  function toast(msg) {
    toastEl.textContent = msg;
    toastEl.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toastEl.classList.remove('show'), 2200);
  }

  /* ---------- 屏幕切换 ---------- */
  function setScreen(name) {
    if (name !== 'processing') stopProcessing();
    if (name !== 'loaded') showPresetSave(false);
    state.screen = name;
    screens.forEach((s) => s.classList.toggle('is-active', s.dataset.screen === name));
    if (name === 'empty') resetDropzone();
    if (name === 'loaded') renderLoaded();
    if (name === 'done') renderDone();
    updateReviewBar();
  }

  function renderLoaded() {
    fileThumb.src = previewImg.getAttribute('src');
    fileNameEl.textContent = state.file.name;
    const f = state.file;
    fileMetaEl.textContent = `${f.duration} · ${f.width}×${f.height} · ${f.fps} 帧`;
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
      const on = c.dataset.card === state.card;
      c.classList.toggle('is-selected', on);
      c.setAttribute('aria-checked', String(on));
    });
    const s = state.settings;
    const f = state.file;
    const scale = modelScale(s.clarityModel);
    const o = outSize(scale);
    const fpsOut = f.fps * 2;

    el.resultClarity.textContent = scale === 1
      ? `${f.width}×${f.height}（保持原大小）`
      : `${f.width}×${f.height} → ${o.w}×${o.h}`;
    el.resultSmooth.textContent = `${f.fps} 帧 → ${fpsOut} 帧`;
    el.resultBoth.textContent = `${o.w}×${o.h} · ${fpsOut} 帧`;
    etaText.textContent = '预计约 ' + fmtDuration(etaSeconds(state.card, s.clarityModel, s.interpModel));
  }

  function renderConfig() {
    const s = state.settings;
    const f = state.file;
    el.upscaleRow.hidden = !hasUpscale();
    el.interpRow.hidden = !hasInterp();

    el.clarityModel.value = s.clarityModel;
    el.interpModel.value = s.interpModel;

    const scale = modelScale(s.clarityModel);
    const o = outSize(scale);
    el.upscaleHint.textContent = scale === 1
      ? `保持 ${f.width}×${f.height}，只修复画质`
      : `输出 ${o.w}×${o.h}`;
    el.interpHint.textContent = `${f.fps} 帧 → ${f.fps * 2} 帧`;
  }

  function renderSheet() {
    const s = state.settings;
    toggleSeg(el.qualitySeg, 'quality', s.quality);
    toggleSeg(el.speedSeg, 'speed', s.speed);
    el.outDir.textContent = s.outDir;
  }

  /* ---------- 预设 ---------- */
  // 设置全是默认值（自动模型 + 高画质 + 自动速度）时，预设就是当前卡片对应的内置预设；否则是自定义
  function refreshPresetId() {
    const s = state.settings;
    const clean = s.clarityModel === 'auto' && s.interpModel === 'auto'
      && s.quality === 'high' && s.speed === 'auto';
    state.presetId = clean ? 'builtin-' + state.card : 'custom';
  }

  function rebuildPresetOptions() {
    const sel = el.presetSelect;
    const list = [];
    Object.keys(BUILTIN_PRESETS).forEach((id) => list.push({ id, name: BUILTIN_PRESETS[id].name }));
    if (state.presetId === 'custom') list.push({ id: 'custom', name: '自定义设置' });
    state.userPresets.forEach((p) => list.push({ id: p.id, name: p.name }));
    sel.innerHTML = '';
    list.forEach((o) => {
      const op = document.createElement('option');
      op.value = o.id;
      op.textContent = o.name;
      sel.appendChild(op);
    });
    sel.value = state.presetId;
    const isUser = state.userPresets.some((p) => p.id === state.presetId);
    el.deletePresetBtn.hidden = !isUser;
  }

  function applyBuiltin(card) {
    state.card = card;
    Object.assign(state.settings, {
      clarityModel: 'auto', interpModel: 'auto', quality: 'high', speed: 'auto',
    });
  }

  function selectCard(card) {
    if (state.card === card) return;
    state.card = card;
    refreshPresetId();
    renderAll();
  }

  cards.forEach((c) => c.addEventListener('click', () => selectCard(c.dataset.card)));

  // 单选组（卡片、分段控件）支持方向键切换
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

  function changeSetting(patch) {
    Object.assign(state.settings, patch);
    refreshPresetId();
    renderAll();
  }

  el.clarityModel.addEventListener('change', () => changeSetting({ clarityModel: el.clarityModel.value }));
  el.interpModel.addEventListener('change', () => changeSetting({ interpModel: el.interpModel.value }));

  /* ---------- 载入文件（原型：点击 = 选一段演示视频；拖入 = 用真实文件名） ---------- */
  function loadFile(name) {
    const clean = (name || DEMO_FILE.name).trim() || DEMO_FILE.name;
    const base = clean.replace(/\.[^.]+$/, '') || '视频';
    state.file = { ...DEMO_FILE, name: clean, base };
    setScreen('loaded');
  }

  function resetDropzone() {
    dragDepth = 0;
    dropzone.classList.remove('is-dragging');
    dropTitle.textContent = '把视频拖到这里';
  }

  dropzone.addEventListener('click', () => loadFile(state.file.name));

  let dragDepth = 0;
  dropzone.addEventListener('dragenter', (e) => {
    e.preventDefault();
    dragDepth += 1;
    dropzone.classList.add('is-dragging');
    dropTitle.textContent = '松开就好';
  });
  dropzone.addEventListener('dragover', (e) => {
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
  });
  dropzone.addEventListener('dragleave', (e) => {
    e.preventDefault();
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) resetDropzone();
  });
  dropzone.addEventListener('drop', (e) => {
    e.preventDefault();
    resetDropzone();
    const f = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
    if (f) loadFile(f.name);
  });
  ['dragover', 'drop'].forEach((ev) => {
    window.addEventListener(ev, (e) => {
      if (!dropzone.contains(e.target)) e.preventDefault();
    });
  });

  changeFileBtn.addEventListener('click', () => setScreen('empty'));
  doneChangeFileBtn.addEventListener('click', () => setScreen('empty'));
  startBtn.addEventListener('click', startProcessing);

  /* ---------- 处理中（模拟） ---------- */
  function startProcessing() {
    if (state.sheetOpen) openSheet(false, { silent: true });
    showPresetSave(false);
    run.card = state.card;
    run.clarityModel = state.settings.clarityModel;
    run.interpModel = state.settings.interpModel;
    run.seconds = etaSeconds(run.card, run.clarityModel, run.interpModel);
    state.paused = false;
    state.progress = 0;
    proc.elapsed = 0;
    proc.start = performance.now();
    proc.phase = 'run';
    setScreen('processing');
    updateProcUI();
    cancelAnimationFrame(proc.raf);
    proc.raf = requestAnimationFrame(tick);
  }

  function stopProcessing() {
    cancelAnimationFrame(proc.raf);
    proc.raf = 0;
    state.paused = false;
  }

  function tick(now) {
    if (state.screen !== 'processing' || state.paused) return;
    if (proc.phase === 'run') {
      const elapsed = proc.elapsed + (now - proc.start);
      const p = Math.min(1, elapsed / PROC_TOTAL);
      state.progress = p;
      if (p >= 1) {
        proc.phase = 'finalize';
        proc.saveStart = now;
      }
      updateProcUI();
      proc.raf = requestAnimationFrame(tick);
      return;
    }
    // 正在保存
    updateProcUI();
    if (now - proc.saveStart >= 900) {
      finishProcessing();
      return;
    }
    proc.raf = requestAnimationFrame(tick);
  }

  function finishProcessing() {
    cancelAnimationFrame(proc.raf);
    proc.raf = 0;
    proc.phase = 'run';
    state.progress = 1;
    state.paused = false;
    setScreen('done');
  }

  function pauseProcessing() {
    if (proc.phase !== 'run') return;
    proc.elapsed += performance.now() - proc.start;
    state.paused = true;
    cancelAnimationFrame(proc.raf);
    proc.raf = 0;
    updateProcUI();
  }

  function resumeProcessing() {
    if (!state.paused) return;
    state.paused = false;
    proc.start = performance.now();
    proc.raf = requestAnimationFrame(tick);
    updateProcUI();
  }

  function fmtRemain(sec) {
    const s = Math.max(0, Math.ceil(sec));
    if (s <= 0) return '不到 1 秒';
    if (s < 60) return s + ' 秒';
    return Math.floor(s / 60) + ' 分 ' + (s % 60) + ' 秒';
  }

  function updateProcUI() {
    const finalizing = proc.phase === 'finalize';
    const paused = state.paused && !finalizing;

    procStage.textContent = finalizing ? '正在保存…' : paused ? '已暂停' : CARD_STAGE[run.card];
    procScreen.classList.toggle('is-paused', paused);

    const shown = finalizing ? 1 : state.progress;
    progressFill.style.width = (shown * 100).toFixed(2) + '%';
    const rounded = finalizing ? 100 : Math.min(99, Math.floor(shown * 100));
    progressTrack.setAttribute('aria-valuenow', String(rounded));
    procPct.textContent = rounded + '%';

    if (finalizing) procEta.textContent = '马上就好';
    else if (paused) procEta.textContent = '点「继续」接着处理';
    else procEta.textContent = '还剩 ' + fmtRemain((1 - state.progress) * run.seconds);

    pauseBtn.disabled = finalizing;
    const mode = finalizing || !paused ? 'pause' : 'play';
    if (pauseBtn.dataset.mode !== mode) {
      pauseBtn.dataset.mode = mode;
      pauseBtn.innerHTML = mode === 'play'
        ? '<svg class="icon" aria-hidden="true"><use href="#i-play"/></svg><span>继续</span>'
        : '<svg class="icon" aria-hidden="true"><use href="#i-pause"/></svg><span>暂停</span>';
    }
  }

  pauseBtn.addEventListener('click', () => {
    if (state.screen !== 'processing' || proc.phase !== 'run') return;
    if (state.paused) resumeProcessing();
    else pauseProcessing();
  });
  cancelBtn.addEventListener('click', () => setScreen('loaded'));

  /* ---------- 完成 ---------- */
  function renderDone() {
    const f = state.file;
    const isClear = run.card !== 'smoothness';
    const isSmooth = run.card !== 'clarity';
    const o = outSize(isClear ? modelScale(run.clarityModel) : 1);
    const res = `${o.w}×${o.h}`;
    const fps = isSmooth ? f.fps * 2 : f.fps;
    const outName = f.base + CARD_SUFFIX[run.card] + '.mp4';
    const meta = `${res} · ${fps} 帧`;

    doneSub.textContent = outName + ' · ' + meta + ' · 用时 ' + fmtDuration(run.seconds);
    const nameEl = recentFirst.querySelector('.recent-name');
    const metaEl = recentFirst.querySelector('.recent-meta');
    if (nameEl) nameEl.textContent = outName;
    if (metaEl) metaEl.textContent = meta + ' · 刚刚';
    setComparePos(0.5);
  }

  /* ---------- 前后对比滑块 ---------- */
  let comparePos = 0.5;
  function setComparePos(p) {
    comparePos = Math.max(0, Math.min(1, p));
    compare.style.setProperty('--pos', (comparePos * 100).toFixed(2) + '%');
    compare.setAttribute('aria-valuenow', String(Math.round(comparePos * 100)));
    tagBefore.style.opacity = comparePos < 0.16 ? '0' : '1';
    tagAfter.style.opacity = comparePos > 0.84 ? '0' : '1';
  }

  let dragId = null;
  function moveCompare(clientX) {
    const r = compare.getBoundingClientRect();
    if (r.width > 0) setComparePos((clientX - r.left) / r.width);
  }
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

  openFolderBtn.addEventListener('click', () => toast('静态原型：正式版会打开结果所在的文件夹'));
  recentFirst.addEventListener('click', () => toast('静态原型：正式版会打开结果所在的文件夹'));
  $$('.recent-item').forEach((item, i) => {
    if (i > 0) item.addEventListener('click', () => toast('静态原型：正式版会打开结果所在的文件夹'));
  });
  againBtn.addEventListener('click', () => startProcessing());
  switchPlanBtn.addEventListener('click', () => setScreen('loaded'));

  /* ---------- 更多设置 Sheet ---------- */
  let lastFocus = null;
  function openSheet(open, opts = {}) {
    if (state.sheetOpen === open) { updateReviewBar(); return; }
    const { silent = false } = opts;
    state.sheetOpen = open;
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
    updateReviewBar();
  }

  gearBtn.addEventListener('click', () => openSheet(!state.sheetOpen));
  sheetClose.addEventListener('click', () => openSheet(false));
  scrim.addEventListener('click', () => openSheet(false));
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && state.sheetOpen) {
      e.preventDefault();
      openSheet(false);
    }
  });

  /* ---------- 设置项 ---------- */
  function toggleSeg(seg, key, value) {
    $$('button', seg).forEach((b) => {
      const on = b.dataset[key] === value;
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-checked', String(on));
    });
  }

  el.qualitySeg.addEventListener('click', (e) => {
    const b = e.target.closest('button[data-quality]');
    if (!b || b.disabled) return;
    changeSetting({ quality: b.dataset.quality });
  });

  el.speedSeg.addEventListener('click', (e) => {
    const b = e.target.closest('button[data-speed]');
    if (!b || b.disabled) return;
    changeSetting({ speed: b.dataset.speed });
  });

  el.changeDirBtn.addEventListener('click', () => toast('静态原型：正式版会在这里选择文件夹'));

  /* ---------- 预设管理（在已载入页） ---------- */
  function showPresetSave(show) {
    el.presetSaveRow.hidden = !show;
    if (show) {
      el.presetNameInput.value = '';
      el.presetNameInput.classList.remove('is-error');
      el.presetNameInput.placeholder = '给预设起个名字';
      el.presetNameInput.focus({ preventScroll: true });
    }
  }

  function savePreset() {
    const input = el.presetNameInput;
    const name = input.value.trim();
    const builtinNames = Object.values(BUILTIN_PRESETS).map((p) => p.name.replace('（内置）', ''));
    const taken = builtinNames.includes(name) || state.userPresets.some((p) => p.name === name);
    if (!name || taken) {
      input.classList.add('is-error');
      input.value = '';
      input.placeholder = !name ? '先起个名字' : '已经有同名的预设了';
      input.focus({ preventScroll: true });
      return;
    }
    const s = state.settings;
    const snapshot = {
      card: state.card,
      clarityModel: s.clarityModel,
      interpModel: s.interpModel,
      quality: s.quality,
      speed: s.speed,
    };
    const id = 'user-' + Date.now();
    state.userPresets.push({ id, name, snapshot });
    state.presetId = id;
    showPresetSave(false);
    renderAll();
    toast('已保存为预设「' + name + '」');
  }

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

  el.deletePresetBtn.addEventListener('click', () => {
    const idx = state.userPresets.findIndex((p) => p.id === state.presetId);
    if (idx < 0) return;
    const name = state.userPresets[idx].name;
    state.userPresets.splice(idx, 1);
    refreshPresetId();
    renderAll();
    toast('已删除预设「' + name + '」');
  });

  el.presetSelect.addEventListener('change', () => {
    const id = el.presetSelect.value;
    if (id === 'custom') return;
    state.presetId = id;
    if (BUILTIN_PRESETS[id]) {
      applyBuiltin(BUILTIN_PRESETS[id].card);
    } else {
      const p = state.userPresets.find((x) => x.id === id);
      if (p) {
        state.card = p.snapshot.card;
        Object.assign(state.settings, {
          clarityModel: p.snapshot.clarityModel,
          interpModel: p.snapshot.interpModel,
          quality: p.snapshot.quality,
          speed: p.snapshot.speed,
        });
      }
    }
    renderAll();
  });

  /* ---------- 主题与演示条 ---------- */
  function setTheme(t) {
    document.documentElement.dataset.theme = t === 'dark' ? 'dark' : 'light';
    updateReviewBar();
  }

  function updateReviewBar() {
    reviewBtns.forEach((b) => {
      const go = b.dataset.go;
      if (b.dataset.themeSet) {
        b.classList.toggle('is-on', document.documentElement.dataset.theme === b.dataset.themeSet);
        return;
      }
      let on = false;
      if (go === 'sheet') on = state.sheetOpen;
      else if (!state.sheetOpen) {
        if (go === 'empty') on = state.screen === 'empty';
        else if (go === 'loaded') on = state.screen === 'loaded';
        else if (go === 'processing') on = state.screen === 'processing';
        else if (go === 'done') on = state.screen === 'done';
      }
      b.classList.toggle('is-on', on);
    });
  }

  reviewBtns.forEach((b) => {
    b.addEventListener('click', () => {
      if (b.dataset.themeSet) { setTheme(b.dataset.themeSet); return; }
      const go = b.dataset.go;
      if (go === 'sheet') { openSheet(!state.sheetOpen); return; }
      if (state.sheetOpen) openSheet(false, { silent: true });
      if (go === 'empty') setScreen('empty');
      else if (go === 'loaded') setScreen('loaded');
      else if (go === 'processing') startProcessing();
      else if (go === 'done') setScreen('done');
    });
  });

  /* ---------- 初始化 ---------- */
  renderAll();
  renderDone();
  updateReviewBar();

  // 支持 ?state=loaded|processing|done&theme=dark&sheet=1&p=37&paused=1 便于走查与截图
  const q = new URLSearchParams(location.search);
  if (q.get('theme') === 'dark') setTheme('dark');
  const st = q.get('state') || 'empty';
  if (st === 'processing') {
    startProcessing();
    const fixed = q.get('p');
    if (fixed !== null) {
      cancelAnimationFrame(proc.raf);
      proc.raf = 0;
      state.progress = Math.max(0, Math.min(1, Number(fixed) / 100 || 0));
      if (state.progress >= 1) {
        proc.phase = 'finalize';
      }
      if (q.get('paused') === '1') state.paused = true;
      updateProcUI();
    }
  } else if (st === 'loaded' || st === 'done' || st === 'empty') {
    setScreen(st);
  }
  if (q.get('sheet') === '1') openSheet(true, { silent: true });
})();
