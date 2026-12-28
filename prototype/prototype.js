/* ============================================================
   10VE · 界面原型交互（P2.0 验收用）
   仅模拟状态与反馈，不接真实引擎。
   ============================================================ */
(() => {
  'use strict';

  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));

  /* ---------- 演示数据 ---------- */
  const DEMO_FILE = { name: '海边的小狗.mp4', meta: '2 分 13 秒 · 1280×720 · 30 帧', base: '海边的小狗' };

  // 与 models/catalog.json 一致的友好名（不出现文件名）
  const UPSCALE_MODELS = [
    { id: 'auto', scale: 0 },                       // 0 = 2× / 4× 都可选
    { id: 'realesrgan-x4plus', scale: 4 },
    { id: 'esrgan-x4plus-anime', scale: 4 },
    { id: 'openproteus-2x', scale: 2 },
    { id: 'span-4x-nomos8k', scale: 4 },
    { id: 'animejanai-v3-sharp-2x', scale: 2 },
    { id: 'deh264', scale: 1 },
    { id: 'drunet', scale: 1 },
  ];

  const CARD_STAGE = {
    clarity: '正在让画面更清楚',
    smoothness: '正在让动作更流畅',
    both: '正在让画面更清楚、更流畅',
  };
  const CARD_ETA = {
    clarity: '预计约 2 分钟',
    smoothness: '预计约 40 秒',
    both: '预计约 3 分钟',
  };
  const DONE_INFO = {
    clarity: { suffix: '_clear', meta: '5120×2880 · 30 帧', time: '2 分 05 秒' },
    smoothness: { suffix: '_smooth', meta: '1280×720 · 60 帧', time: '48 秒' },
    both: { suffix: '_enhanced', meta: '5120×2880 · 60 帧', time: '2 分 39 秒' },
  };
  const BUILTIN_PRESETS = {
    'builtin-clarity': { name: '更清楚（内置）', card: 'clarity' },
    'builtin-smoothness': { name: '更流畅（内置）', card: 'smoothness' },
    'builtin-both': { name: '两个都要（内置）', card: 'both' },
  };
  const PROC_TOTAL = 12000;      // 原型模拟的总时长（毫秒）
  const DONE_TOTAL_SEC = 159;    // 完成后展示的“用时”（与实际处理时间一致）

  /* ---------- 状态 ---------- */
  const state = {
    screen: 'empty',
    card: 'both',
    paused: false,
    progress: 0,
    file: { ...DEMO_FILE },
    settings: {
      clarityModel: 'auto',
      scale: 4,
      smooth: true,
      interpModel: 'auto',
      quality: 'high',
      speed: 'auto',
      outDir: 'D:\\Videos\\10VE',
    },
    presetId: 'builtin-both',
    userPresets: [],
    sheetOpen: false,
  };
  const proc = { raf: 0, start: 0, elapsed: 0, phase: 'run', saveStart: 0 };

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
    clarityModel: $('#clarityModel'),
    scaleSeg: $('#scaleSeg'),
    scaleHelp: $('#scaleHelp'),
    smoothSwitch: $('#smoothSwitch'),
    interpBox: $('#interpBox'),
    interpModel: $('#interpModel'),
    qualitySeg: $('#qualitySeg'),
    speedSeg: $('#speedSeg'),
    outDir: $('#outDir'),
    changeDirBtn: $('#changeDirBtn'),
    presetSelect: $('#presetSelect'),
    presetActions: $('#presetActions'),
    deletePresetBtn: $('#deletePresetBtn'),
    savePresetBtn: $('#savePresetBtn'),
    presetSaveRow: $('#presetSaveRow'),
    presetNameInput: $('#presetNameInput'),
    presetSaveConfirm: $('#presetSaveConfirm'),
    presetSaveCancel: $('#presetSaveCancel'),
  };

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
    state.screen = name;
    screens.forEach((s) => s.classList.toggle('is-active', s.dataset.screen === name));
    if (name === 'empty') resetDropzone();
    if (name === 'loaded') renderLoaded();
    if (name === 'done') renderDone();
    updateReviewBar();
  }

  function renderLoaded() {
    fileThumb.src = previewImg.src;
    fileNameEl.textContent = state.file.name;
    fileMetaEl.textContent = state.file.meta;
    renderCards();
  }

  function renderCards() {
    cards.forEach((c) => {
      const on = c.dataset.card === state.card;
      c.classList.toggle('is-selected', on);
      c.setAttribute('aria-checked', String(on));
    });
    etaText.textContent = CARD_ETA[state.card];
  }

  function selectCard(card, opts = {}) {
    const { syncPreset = true } = opts;
    state.card = card;
    if (syncPreset) {
      state.settings.clarityModel = 'auto';
      state.settings.scale = 4;
      state.settings.smooth = card !== 'clarity';
      state.settings.interpModel = 'auto';
      state.presetId = 'builtin-' + card;
      syncSettingsUI();
    }
    renderCards();
  }

  cards.forEach((c) => c.addEventListener('click', () => selectCard(c.dataset.card)));

  /* ---------- 载入文件（原型：点击 = 选一段演示视频；拖入 = 用真实文件名） ---------- */
  function loadFile(name) {
    const clean = (name || DEMO_FILE.name).trim() || DEMO_FILE.name;
    const base = clean.replace(/\.[^.]+$/, '') || '视频';
    state.file = { name: clean, meta: DEMO_FILE.meta, base };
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
    previewImg.src = fileThumb.src || previewImg.src; // 保持同一张演示画面
    const finalizing = proc.phase === 'finalize';
    const paused = state.paused && !finalizing;

    procStage.textContent = finalizing ? '正在保存…' : paused ? '已暂停' : CARD_STAGE[state.card];
    procScreen.classList.toggle('is-paused', paused);

    const shown = finalizing ? 1 : state.progress;
    progressFill.style.width = (shown * 100).toFixed(2) + '%';
    const rounded = finalizing ? 100 : Math.min(99, Math.floor(shown * 100));
    progressTrack.setAttribute('aria-valuenow', String(rounded));
    procPct.textContent = rounded + '%';

    if (finalizing) procEta.textContent = '马上就好';
    else if (paused) procEta.textContent = '点「继续」接着处理';
    else procEta.textContent = '还剩 ' + fmtRemain((1 - state.progress) * DONE_TOTAL_SEC);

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
    const info = DONE_INFO[state.card];
    const outName = state.file.base + info.suffix + '.mp4';
    doneSub.textContent = outName + ' · ' + info.meta + ' · 用时 ' + info.time;
    const nameEl = recentFirst.querySelector('.recent-name');
    const metaEl = recentFirst.querySelector('.recent-meta');
    if (nameEl) nameEl.textContent = outName;
    if (metaEl) metaEl.textContent = info.meta + ' · 刚刚';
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
    if (!open) showPresetSave(false);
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

  function markCustom() {
    if (state.presetId !== 'custom') {
      state.presetId = 'custom';
      rebuildPresetOptions();
    }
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

  function syncSettingsUI() {
    const s = state.settings;
    el.clarityModel.value = s.clarityModel;

    // 倍率：由所选方案支持的倍率决定
    const model = UPSCALE_MODELS.find((m) => m.id === s.clarityModel);
    const fixed = model ? model.scale : 0;
    $$('button', el.scaleSeg).forEach((b) => {
      const v = Number(b.dataset.scale);
      const allowed = fixed === 0 || fixed === v;
      b.disabled = !allowed;
      const on = allowed && v === s.scale;
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-checked', String(on));
    });
    el.scaleHelp.textContent =
      fixed === 1 ? '这个方案只改善画质，不改变画面大小。'
        : fixed === 2 ? '这个方案固定为 2× 放大。'
          : fixed === 4 ? '这个方案固定为 4× 放大。'
            : '4× 更清晰，处理时间也更长；2× 更快一些。';

    // 流畅
    el.smoothSwitch.setAttribute('aria-checked', String(s.smooth));
    el.interpBox.classList.toggle('is-hidden', !s.smooth);
    el.interpModel.value = s.interpModel;

    // 质量 / 速度
    toggleSeg(el.qualitySeg, 'quality', s.quality);
    toggleSeg(el.speedSeg, 'speed', s.speed);

    el.outDir.textContent = s.outDir;
    rebuildPresetOptions();
  }

  el.clarityModel.addEventListener('change', () => {
    state.settings.clarityModel = el.clarityModel.value;
    const m = UPSCALE_MODELS.find((x) => x.id === state.settings.clarityModel);
    if (m && (m.scale === 2 || m.scale === 4)) state.settings.scale = m.scale;
    markCustom();
    syncSettingsUI();
  });

  el.scaleSeg.addEventListener('click', (e) => {
    const b = e.target.closest('button[data-scale]');
    if (!b || b.disabled) return;
    state.settings.scale = Number(b.dataset.scale);
    markCustom();
    syncSettingsUI();
  });

  el.smoothSwitch.addEventListener('click', () => {
    state.settings.smooth = !state.settings.smooth;
    markCustom();
    syncSettingsUI();
  });

  el.interpModel.addEventListener('change', () => {
    state.settings.interpModel = el.interpModel.value;
    markCustom();
    syncSettingsUI();
  });

  el.qualitySeg.addEventListener('click', (e) => {
    const b = e.target.closest('button[data-quality]');
    if (!b || b.disabled) return;
    state.settings.quality = b.dataset.quality;
    markCustom();
    syncSettingsUI();
  });

  el.speedSeg.addEventListener('click', (e) => {
    const b = e.target.closest('button[data-speed]');
    if (!b || b.disabled) return;
    state.settings.speed = b.dataset.speed;
    markCustom();
    syncSettingsUI();
  });

  el.changeDirBtn.addEventListener('click', () => toast('静态原型：正式版会在这里选择文件夹'));

  /* ---------- 预设 ---------- */
  function showPresetSave(show) {
    el.presetSaveRow.hidden = !show;
    el.presetActions.hidden = show;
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
    const taken = Object.values(BUILTIN_PRESETS).some((p) => p.name.replace('（内置）', '') === name)
      || state.userPresets.some((p) => p.name === name);
    if (!name || taken) {
      input.classList.add('is-error');
      input.value = '';
      input.placeholder = !name ? '先起个名字' : '已经有同名的预设了';
      input.focus({ preventScroll: true });
      return;
    }
    const snapshot = {
      card: state.card,
      clarityModel: state.settings.clarityModel,
      scale: state.settings.scale,
      smooth: state.settings.smooth,
      interpModel: state.settings.interpModel,
      quality: state.settings.quality,
      speed: state.settings.speed,
    };
    const id = 'user-' + Date.now();
    state.userPresets.push({ id, name, snapshot });
    state.presetId = id;
    showPresetSave(false);
    syncSettingsUI();
    el.presetSelect.value = id;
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
    state.presetId = 'custom';
    syncSettingsUI();
    toast('已删除预设「' + name + '」');
  });

  el.presetSelect.addEventListener('change', () => {
    const id = el.presetSelect.value;
    if (id === 'custom') return;
    state.presetId = id;
    if (BUILTIN_PRESETS[id]) {
      const card = BUILTIN_PRESETS[id].card;
      state.card = card;
      state.settings.clarityModel = 'auto';
      state.settings.scale = 4;
      state.settings.smooth = card !== 'clarity';
      state.settings.interpModel = 'auto';
    } else {
      const p = state.userPresets.find((x) => x.id === id);
      if (p) {
        state.card = p.snapshot.card;
        state.settings.clarityModel = p.snapshot.clarityModel;
        state.settings.scale = p.snapshot.scale;
        state.settings.smooth = p.snapshot.smooth;
        state.settings.interpModel = p.snapshot.interpModel;
        state.settings.quality = p.snapshot.quality;
        state.settings.speed = p.snapshot.speed;
      }
    }
    renderCards();
    syncSettingsUI();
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
  syncSettingsUI();
  renderCards();
  renderDone();
  updateReviewBar();

  // 支持 ?state=loaded|processing|done&theme=dark&sheet=1&p=37&paused=1&phase=finalize 便于走查与截图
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
