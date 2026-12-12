(() => {
  let active = false;
  let editorMenu;
  const frameRatios = {landscape: [16, 9], vertical: [9, 16], square: [1, 1]};

  const icon = shape => `<svg viewBox="0 0 24 24" width="18" height="18" fill="none"
    stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"
    aria-hidden="true"><path d="${shape}"/></svg>`;
  const layout = `
    <div class="modal-header"><h2 id="clip-editor-title">Edit clip</h2><p class="clip-editor-name"></p></div>
    <div class="installation-body">
      <div class="clip-editor-workspace" data-popup-loading="true">
        <section class="clip-editor-preview" aria-label="Video preview">
          <div class="clip-preview-stage">
            <video controls playsinline preload="metadata" aria-label="Clip editor preview"></video>
            <div class="clip-crop-guide" data-crop-guide hidden aria-hidden="true"></div>
            <span class="clip-stage-badge" data-stage-badge hidden></span>
          </div>
          <div class="clip-editor-transport">
            <div class="clip-editor-buttons">
              <button type="button" class="primary-button clip-play-toggle" data-play-toggle aria-pressed="false"
                title="Play or pause preview (Space)">${icon('M7 5l12 7-12 7Z')}<span>Play</span></button>
              <button type="button" class="subtle-button clip-jump-btn" data-jump-sec="-5"
                aria-label="Back 5 seconds" title="Skip back 5 seconds (J)">-5s</button>
              <button type="button" class="subtle-button clip-frame-step" data-step="-1"
                aria-label="Previous frame" title="Previous frame (Left arrow)">${icon('M6 5v14M18 5l-9 7 9 7Z')}</button>
              <button type="button" class="subtle-button clip-frame-step" data-step="1"
                aria-label="Next frame" title="Next frame (Right arrow)">${icon('M18 5v14M6 5l9 7-9 7Z')}</button>
              <button type="button" class="subtle-button clip-jump-btn" data-jump-sec="5"
                aria-label="Forward 5 seconds" title="Skip forward 5 seconds (L)">+5s</button>
              <button type="button" class="subtle-button" data-preview aria-pressed="false"
                title="Play only kept sections with fades">Preview cuts</button>
              <label class="clip-speed-label" title="Playback speed"><span class="sr-only">Playback speed</span><select data-speed aria-label="Playback speed"><option value="0.5">0.5×</option><option value="1" selected>1×</option><option value="1.5">1.5×</option><option value="2">2×</option></select></label>
              <button type="button" class="subtle-button clip-frame-step" data-snapshot aria-label="Save frame PNG"
                title="Save current frame as PNG">${icon('M4 7h3l2-2h6l2 2h3a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2Zm8 9a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z')}</button>
            </div>
            <output data-position aria-live="off">0:00.00</output>
          </div>
        </section>
        <section class="clip-editor-track" aria-label="Timeline">
          <div class="clip-editor-timeline-tools">
            <div class="clip-timeline-heading">
              <h3>Timeline</h3>
              <span class="clip-shortcut-hint">Space play · I/O set range · S split · Del cut</span>
            </div>
            <div class="clip-editor-buttons">
              <button type="button" class="subtle-button clip-quick-jump" data-goto="start" title="Jump playhead to In point">Go to In</button>
              <button type="button" class="subtle-button clip-quick-jump" data-goto="end" title="Jump playhead to Out point">Go to Out</button>
              <label class="clip-editor-moments" hidden><select data-editor-moments aria-label="Recorded moments"><option value="">Moments</option></select></label>
              <label>Zoom <input data-zoom type="range" min="1" max="8" step="1" value="1"></label>
              <button type="button" class="subtle-button" data-fit title="Fit the entire timeline" disabled>Fit</button>
            </div>
          </div>
          <div class="clip-timeline-scroll">
            <div class="clip-timeline" tabindex="0" role="group" aria-label="Video timeline"
              title="Click or drag to scrub. Drag handles to trim. Alt + Left or Right jumps between cuts. Home and End go to the first or last frame.">
              <div class="clip-thumbnails" aria-hidden="true"></div>
              <canvas class="clip-waveform" aria-hidden="true"></canvas>
              <div class="clip-kept" aria-hidden="true"></div>
              <div class="clip-moment-ticks" aria-hidden="true"></div>
              <div class="clip-selection">
                <button type="button" data-handle="start" role="slider" aria-label="Selection start"></button>
                <button type="button" data-handle="end" role="slider" aria-label="Selection end"></button>
              </div>
              <div class="clip-hover-time" data-hover-time hidden aria-hidden="true">0:00.00</div>
              <div class="clip-playhead" aria-hidden="true"></div>
              <div class="clip-ruler" aria-hidden="true"></div>
            </div>
          </div>
        </section>
        <section class="clip-editor-inspector" aria-label="Cut controls">
          <div class="clip-editor-timeline-tools">
            <div>
              <h3>Selection</h3>
              <span class="clip-selected-span" data-selected-span></span>
            </div>
            <button type="button" class="subtle-button" data-loop aria-pressed="false" title="Loop between In and Out">Loop selection</button>
          </div>
          <div class="clip-editor-selection">
            <label>In (seconds)<input data-start type="number" min="0" step="0.001" value="0"></label>
            <button type="button" class="subtle-button" data-mark="start" aria-keyshortcuts="I" title="Set In at playhead (I)">Set In (I)</button>
            <label>Out (seconds)<input data-end type="number" min="0" step="0.001"></label>
            <button type="button" class="subtle-button" data-mark="end" aria-keyshortcuts="O" title="Set Out at playhead (O)">Set Out (O)</button>
          </div>
          <div class="clip-editor-tools">
            <div class="clip-editor-buttons" role="group" aria-label="Cut tools">
              <button type="button" class="subtle-button" data-split aria-keyshortcuts="S" title="Split section at the playhead (S)">${icon('M12 3v18M4 7h4v10H4M20 7h-4v10h4')}Split</button>
              <button type="button" class="subtle-button" data-remove aria-keyshortcuts="Delete" title="Cut out the selected range (Delete)">Remove</button>
              <button type="button" class="subtle-button" data-keep title="Trim clip to only the selected range">Trim to selection</button>
            </div>
            <div class="clip-editor-buttons" role="group" aria-label="Edit history">
              <button type="button" class="subtle-button" data-undo title="Undo (Ctrl+Z)">${icon('m8 5-5 5 5 5M3 10h11a6 6 0 0 1 6 6')}Undo</button>
              <button type="button" class="subtle-button" data-redo title="Redo (Ctrl+Shift+Z)">${icon('m16 5 5 5-5 5M21 10H10a6 6 0 0 0-6 6')}Redo</button>
              <button type="button" class="subtle-button" data-reset>Reset</button>
            </div>
          </div>
          <div class="clip-editor-summary">
            <span data-summary></span>
          </div>
          <div class="clip-cut-list" role="group" aria-label="Retained sections"></div>
          <div class="clip-audio-fades" role="group" aria-label="Audio and fades">
            <div class="clip-audio-row">
              <label class="clip-mute-check"><input type="checkbox" data-mute> Mute audio</label>
              <label class="clip-volume-control">Volume <input type="range" data-volume min="0" max="200" step="5" value="100"><output data-volume-label>100%</output></label>
            </div>
            <div class="clip-fade-row">
              <label>Fade in <select data-fade-in><option value="0" selected>Off</option><option value="0.5">0.5 s</option><option value="1">1.0 s</option><option value="2">2.0 s</option></select></label>
              <label>Fade out <select data-fade-out><option value="0" selected>Off</option><option value="0.5">0.5 s</option><option value="1">1.0 s</option><option value="2">2.0 s</option></select></label>
            </div>
          </div>
          <details class="clip-framing">
            <summary>Framing &amp; quality <span data-framing-summary>Original · High</span></summary>
            <div class="clip-framing-fields">
              <label>Canvas<select data-frame-ratio><option value="original">Original</option><option value="landscape">Landscape · 16:9</option><option value="vertical">Vertical · 9:16</option><option value="square">Square · 1:1</option></select></label>
              <label>Scale<select data-frame-fit><option value="contain">Fit to canvas</option><option value="cover">Fill canvas</option></select></label>
              <label>Quality<select data-quality><option value="high" selected>High</option><option value="medium">Balanced</option><option value="low">Compact</option></select></label>
              <button type="button" class="subtle-button" data-frame-reset>Reset</button>
            </div>
          </details>
        </section>
      </div>
    </div>
    <div class="installation-footer">
      <p role="status" data-status>Loading recording…</p>
      <progress max="1" value="0" aria-label="Export progress" hidden></progress>
      <button type="button" class="subtle-button" data-draft hidden>Save draft</button>
      <button type="button" class="subtle-button" data-close>Close</button>
      <button type="button" class="primary-button" data-export disabled>Export…</button>
    </div>`;

  function formatTime(seconds) {
    const total = Math.max(0, Math.round((seconds || 0) * 100));
    return Math.floor(total / 6000) + ':' + ((total % 6000) / 100).toFixed(2).padStart(5, '0');
  }

  function mediaInput(media, job) {
    return new media.Input({
      formats: media.ALL_FORMATS,
      source: new media.CustomSource({
        maxCacheSize: 2 * 1024 * 1024,
        getSize: () => job.size,
        async read(start, end) {
          const buffer = new Uint8Array(end - start);
          const chunk = 4 * 1024 * 1024;
          for (let offset = start; offset < end; offset += chunk) {
            const bytes = await orbit.readClipExport(job.id, offset, Math.min(end, offset + chunk));
            buffer.set(new Uint8Array(bytes), offset - start);
          }
          return buffer;
        }
      })
    });
  }

  async function open(clip) {
    if (active || !clip) return;
    active = true;
    const origin = document.activeElement;
    document.querySelectorAll('[data-clip-player] video, .ws-player video').forEach(video => video.pause());
    const dialog = document.createElement('dialog');
    dialog.className = 'installation-dialog clip-cut-editor';
    dialog.setAttribute('aria-labelledby', 'clip-editor-title');
    dialog.innerHTML = layout;
    const find = selector => dialog.querySelector(selector);
    const control = name => find('[data-' + name + ']');
    const video = find('video'), timeline = find('.clip-timeline'), scroll = timeline.parentElement;
    const film = find('.clip-thumbnails'), waveform = find('.clip-waveform'), kept = find('.clip-kept'), selection = find('.clip-selection');
    const playhead = find('.clip-playhead'), chips = find('.clip-cut-list');
    const workspace = find('.clip-editor-workspace'), progress = find('progress');
    const start = control('start'), end = control('end'), zoom = control('zoom'), momentPicker = control('editor-moments');
    const playToggle = control('play-toggle'), preview = control('preview'), loop = control('loop'), position = control('position'), status = control('status');
    const speedSelect = control('speed'), volumeInput = control('volume'), volumeLabel = control('volume-label');
    const fadeInSelect = control('fade-in'), fadeOutSelect = control('fade-out'), qualitySelect = control('quality');
    const selectedSpan = control('selected-span'), hoverTime = control('hover-time');
    const stageBadge = control('stage-badge'), cropGuide = control('crop-guide');
    const save = control('export'), closeButton = control('close'), fit = control('fit');
    const draftButton = control('draft'), mute = control('mute');
    find('.clip-editor-name').textContent = clip.gameTitle || clip.source || clip.name;
    const editable = [...workspace.querySelectorAll('button, input, select')];
    const handles = [...selection.querySelectorAll('[data-handle]')];
    const recentStrips = new Map();
    let model, media, inspection, input, sink, audioTrack, confirmation, exporting;
    let originalEdit, closeBaseline, storedDraft, draftError;
    let sourceSize, framing;
    let closed = false, committing = false, stepping = false, writingDraft = false;
    let playbackMode = null, loopRange = null, frameRequest = 0;
    let rangeReference, selectedIndex = -1, sectionButtons = [];
    let requestedFrames = 12, shownFrames = 0, drawing = false, zoomTimer, waveformBuckets = null;
    let drag, pointerFrame = 0;

    const clamp = value => Math.max(0, Math.min(model.duration, value));
    const percent = seconds => 100 * seconds / model.duration + '%';
    const frameRatio = control('frame-ratio'), frameFit = control('frame-fit');

    function qualityLabel(value) {
      return value === 'low' ? 'Compact' : value === 'medium' ? 'Balanced' : 'High';
    }

    function syncAudioPreview() {
      const pct = Number(volumeInput.value);
      volumeLabel.textContent = pct + '%';
      video.muted = !!mute.checked;
      video.volume = Math.max(0, Math.min(1, pct / 100));
      syncStageBadge();
    }

    function syncStageBadge() {
      if (!stageBadge) return;
      const badges = [];
      if (Number(speedSelect.value) !== 1) badges.push(speedSelect.value + '×');
      if (mute.checked) badges.push('Muted');
      else if (Number(volumeInput.value) !== 100) badges.push('Vol ' + volumeInput.value + '%');
      const fi = Number(fadeInSelect.value), fo = Number(fadeOutSelect.value);
      if (fi > 0 || fo > 0) badges.push('Fade ' + (fi || 0) + 's/' + (fo || 0) + 's');
      stageBadge.hidden = !badges.length;
      stageBadge.textContent = badges.join(' · ');
    }

    function updateFraming() {
      const ratio = frameRatios[frameRatio.value];
      if (ratio && sourceSize) {
        const units = Math.max(1, Math.floor(Math.max(...sourceSize) / (2 * Math.max(...ratio))));
        framing = {width: 2 * ratio[0] * units, height: 2 * ratio[1] * units, fit: frameFit.value};
        video.style.setProperty('--clip-output-ratio', String(framing.width / framing.height));
        video.dataset.framed = framing.fit;
        if (cropGuide) {
          cropGuide.style.setProperty('--clip-output-ratio', String(framing.width / framing.height));
          cropGuide.hidden = false;
        }
      } else {
        framing = undefined;
        delete video.dataset.framed;
        video.style.removeProperty('--clip-output-ratio');
        if (cropGuide) cropGuide.hidden = true;
      }
      const sizeText = framing ? framing.width + ' × ' + framing.height : 'Original';
      control('framing-summary').textContent = sizeText + ' · ' + qualityLabel(qualitySelect.value);
      frameFit.disabled = !framing || !!exporting || writingDraft;
      control('frame-reset').disabled = (frameRatio.value === 'original' && qualitySelect.value === 'high') || !!exporting || writingDraft;
      syncStageBadge();
      window.OrbitDesktop?.enhance(dialog);
      syncDraftControl();
    }

    const editState = () => {
      const state = {
        duration: model.duration,
        ranges: model.ranges,
        ratio: frameRatio.value,
        fit: frameRatio.value === 'original' ? 'contain' : frameFit.value,
        mute: mute.checked
      };
      const vol = Number(volumeInput.value) / 100;
      const fi = Number(fadeInSelect.value), fo = Number(fadeOutSelect.value);
      const qual = qualitySelect.value;
      if (Math.abs(vol - 1) > 0.001) state.volume = Number(vol.toFixed(2));
      if (fi > 0) state.fadeIn = fi;
      if (fo > 0) state.fadeOut = fo;
      if (qual !== 'high') state.quality = qual;
      return state;
    };
    const editSnapshot = () => JSON.stringify(editState());

    function syncDraftControl() {
      if (!originalEdit) return;
      const current = editSnapshot();
      const canDelete = !!storedDraft && current === storedDraft;
      draftButton.hidden = !!draftError || !storedDraft && current === originalEdit;
      draftButton.disabled = !!exporting || writingDraft;
      draftButton.textContent = canDelete ? 'Delete draft…' : 'Save draft';
      draftButton.dataset.action = canDelete ? 'delete' : 'save';
      if (canDelete) draftButton.removeAttribute('aria-keyshortcuts');
      else draftButton.setAttribute('aria-keyshortcuts', 'Control+S');
    }

    function readSelection() {
      if (start.value === '' || end.value === '') throw Error('Enter a selection start and end.');
      const [range] = OrbitClipCuts.validate([{start: Number(start.value), end: Number(end.value)}], model.duration);
      return range;
    }

    function paintSelection() {
      const left = clamp(Number(start.value));
      const right = Math.max(left, clamp(Number(end.value)));
      selection.style.left = percent(left);
      selection.style.width = percent(right - left);
      if (selectedSpan) selectedSpan.textContent = 'Selected ' + formatTime(Math.max(0, right - left));
      for (const handle of handles) {
        const value = handle.dataset.handle === 'start' ? left : right;
        handle.setAttribute('aria-valuenow', String(value));
        handle.setAttribute('aria-valuetext', formatTime(value));
      }
      const index = model.ranges.findIndex(range => Math.abs(range.start-left)<.00001 && Math.abs(range.end-right)<.00001);
      if (index === selectedIndex) return;
      sectionButtons[selectedIndex]?.setAttribute('aria-pressed', 'false');
      sectionButtons[index]?.setAttribute('aria-pressed', 'true');
      selectedIndex = index;
    }

    function setSelection(left, right) {
      start.value = Number(left.toFixed(6));
      end.value = Number(right.toFixed(6));
      paintSelection();
    }

    function paintCuts() {
      control('undo').disabled = !!exporting || writingDraft || !model.undoStack.length;
      control('redo').disabled = !!exporting || writingDraft || !model.redoStack.length;
      if (rangeReference === model.ranges) return;
      rangeReference = model.ranges;
      selectedIndex = -1;
      const segments = [], buttons = [];
      for (const [index, range] of model.ranges.entries()) {
        const segment = document.createElement('span');
        segment.style.left = percent(range.start);
        segment.style.width = percent(range.end - range.start);
        segments.push(segment);
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'clip-section-button';
        button.dataset.section = index;
        button.setAttribute('aria-pressed', 'false');
        const label = document.createElement('span');
        label.textContent = (index + 1) + ' · ' + formatTime(range.start) + '–' + formatTime(range.end);
        button.append(label);
        if (model.ranges.length > 1) {
          const drop = document.createElement('span');
          drop.className = 'clip-section-drop';
          drop.dataset.dropSection = index;
          drop.title = 'Remove section ' + (index + 1);
          drop.setAttribute('role', 'button');
          drop.setAttribute('aria-label', 'Remove section ' + (index + 1));
          drop.textContent = '×';
          button.append(drop);
        }
        buttons.push(button);
      }
      kept.replaceChildren(...segments);
      chips.replaceChildren(...buttons);
      sectionButtons = buttons;
      const trimmedNote = model.duration - model.seconds > 0.05 ? ' (from ' + formatTime(model.duration) + ')' : '';
      control('summary').textContent = buttons.length + (buttons.length === 1 ? ' section' : ' sections')
        + ' · ' + formatTime(model.seconds) + ' output' + trimmedNote;
      paintSelection();
    }

    function selectSection(range) {
      pausePreview();
      setSelection(range.start, range.end);
      seek(range.start);
    }

    editorMenu = (target, point) => {
      if (!dialog.contains(target) || !model || exporting || writingDraft) return null;
      const button = target.closest('.clip-cut-list [data-section]');
      const onTimeline = timeline.contains(target);
      if (!button && !onTimeline) return null;

      const atPointer = onTimeline && !point?.keyboard && Number.isFinite(point?.x);
      const at = atPointer ? timeAtX(point.x) : video.currentTime;
      const index = button ? Number(button.dataset.section)
        : model.ranges.findIndex(range => at >= range.start && at < range.end);
      const range = model.ranges[index];
      const items = [];
      if (onTimeline) {
        items.push(
          {id: 'clip-timeline-seek', label: 'Move playhead here', run: () => {pausePreview();seek(at);}},
          {id: 'clip-timeline-start', label: 'Set selection start here', run: () => markAtTime('start', at)},
          {id: 'clip-timeline-end', label: 'Set selection end here', run: () => markAtTime('end', at)}
        );
      }
      if (range) {
        if (items.length) items.push({type: 'separator'});
        items.push(
          {id: 'clip-section-split', label: atPointer ? 'Split here' : 'Split at playhead',
            enabled: at > range.start + .000001 && at < range.end - .000001,
            run: () => edit(() => model.split(at))},
          {id: 'clip-section-preview', label: 'Loop section', run: () => {selectSection(range);void play('selection');}},
          {id: 'clip-section-remove', label: 'Remove section', enabled: model.ranges.length > 1, danger: true,
            run: () => edit(() => model.remove(range.start, range.end))}
        );
      }
      return {label: onTimeline ? 'Timeline · ' + formatTime(at) : 'Section ' + (index + 1), items};
    };

    function updatePosition() {
      if (closed || !model) return;
      const current = clamp(video.currentTime);
      const label = formatTime(current) + ' / ' + formatTime(model.duration);
      if (position.textContent !== label) position.textContent = label;
      playhead.style.transform = 'translateX(' + percent(current) + ')';
    }

    function exposeTime(seconds) {
      const offset = timeline.getBoundingClientRect().left - scroll.getBoundingClientRect().left + scroll.scrollLeft;
      const x = offset + timeline.clientWidth * clamp(seconds) / model.duration;
      if (x < scroll.scrollLeft + 12 || x > scroll.scrollLeft + scroll.clientWidth - 12) {
        scroll.scrollLeft = x - scroll.clientWidth / 2;
      }
    }

    function seek(seconds, reveal = true) {
      video.currentTime = Math.max(0, Math.min(model.duration - .000001, seconds));
      if (reveal) exposeTime(video.currentTime);
      updatePosition();
    }

    function syncPlaybackButtons() {
      const isPlaying = !video.paused;
      const editPlaying = isPlaying && playbackMode === 'edit';
      const loopPlaying = isPlaying && playbackMode === 'selection';
      if (playToggle) {
        playToggle.setAttribute('aria-pressed', String(isPlaying));
        playToggle.innerHTML = icon(isPlaying ? 'M7 5h4v14H7ZM13 5h4v14h-4Z' : 'M7 5l12 7-12 7Z')
          + '<span>' + (isPlaying ? 'Pause' : 'Play') + '</span>';
      }
      for (const [button, playing, idleLabel, playingLabel] of [
        [preview, editPlaying, 'Preview cuts', 'Pause preview'],
        [loop, loopPlaying, 'Loop selection', 'Pause loop']
      ]) {
        if (button.getAttribute('aria-pressed') === String(playing)) continue;
        button.setAttribute('aria-pressed', String(playing));
        button.textContent = playing ? playingLabel : idleLabel;
      }
    }

    function pausePreview() {
      playbackMode = null;
      loopRange = null;
      video.style.opacity = '1';
      syncAudioPreview();
      video.pause();
      syncPlaybackButtons();
    }

    function edit(action, unchanged = 'No change to the cut.') {
      if (!model || exporting || writingDraft) return;
      pausePreview();
      try {
        status.textContent = action() ? 'Edit updated.' : unchanged;
        paintCuts();
        syncDraftControl();
      } catch (error) {
        status.textContent = error.message;
      }
    }

    function previewOffsetFor(time) {
      let elapsed = 0;
      for (const range of model.ranges) {
        if (time <= range.end) return elapsed + Math.max(0, time - range.start);
        elapsed += range.end - range.start;
      }
      return elapsed;
    }

    function applyPreviewFades(current) {
      if (playbackMode !== 'edit') {
        video.style.opacity = '1';
        return;
      }
      const fi = Number(fadeInSelect.value), fo = Number(fadeOutSelect.value);
      const total = model.seconds;
      const safeFi = Math.min(fi, total * 0.45), safeFo = Math.min(fo, total * 0.45);
      const elapsed = previewOffsetFor(current);
      let gain = 1;
      if (safeFi > 0 && elapsed < safeFi) gain = Math.min(gain, Math.max(0, elapsed / safeFi));
      if (safeFo > 0 && total - elapsed < safeFo) gain = Math.min(gain, Math.max(0, (total - elapsed) / safeFo));
      video.style.opacity = String(0.15 + 0.85 * gain);
      if (!mute.checked) video.volume = Math.max(0, Math.min(1, (Number(volumeInput.value) / 100) * gain));
    }

    function tick() {
      if (!model || closed) return;
      if (playbackMode === 'selection' && loopRange) {
        if (video.currentTime < loopRange.start || video.currentTime >= loopRange.end) return seek(loopRange.start, false);
      } else if (playbackMode === 'edit') {
        const next = model.next(video.currentTime);
        if (!next) pausePreview();
        else if (video.currentTime < next.start) return seek(next.start, false);
        else applyPreviewFades(video.currentTime);
      }
      updatePosition();
    }

    function cancelFrame() {
      if (!frameRequest) return;
      if (video.cancelVideoFrameCallback) video.cancelVideoFrameCallback(frameRequest);
      else cancelAnimationFrame(frameRequest);
      frameRequest = 0;
    }

    function onFrame() {
      frameRequest = 0;
      tick();
      if (!closed && !video.paused) scheduleFrame();
    }

    function scheduleFrame() {
      frameRequest = video.requestVideoFrameCallback
        ? video.requestVideoFrameCallback(onFrame)
        : requestAnimationFrame(onFrame);
    }

    async function play(mode) {
      if (!model || exporting) return;
      if (!video.paused && playbackMode === mode) {
        pausePreview();
        return;
      }
      try {
        const range = mode === 'selection' ? readSelection() : model.next(video.currentTime) || model.ranges[0];
        loopRange = mode === 'selection' ? range : null;
        playbackMode = mode;
        if (mode === 'selection' || video.currentTime < range.start || video.currentTime >= range.end) seek(range.start);
        await video.play();
        if (!closed) syncPlaybackButtons();
      } catch (error) {
        if (!closed && error.name !== 'AbortError') {
          pausePreview();
          status.textContent = error.message;
        }
      }
    }

    async function step(direction) {
      if (!sink || exporting || stepping) return;
      stepping = true;
      pausePreview();
      let current, next;
      try {
        current = await sink.getSample(video.currentTime);
        if (!current || closed) return;
        const time = direction < 0 ? current.timestamp - .000001 : current.timestamp + current.duration + .000001;
        next = await sink.getSample(Math.max(0, Math.min(model.duration - .000001, time)));
        if (next && !closed) seek(next.timestamp);
      } catch (error) {
        if (!closed) status.textContent = error.message;
      } finally {
        current?.close();
        next?.close();
        stepping = false;
      }
    }

    function renderFrame(sample) {
      const canvas = document.createElement('canvas');
      canvas.width = 144;
      canvas.height = 80;
      if (sample) {
        const scale = Math.min(canvas.width / sample.displayWidth, canvas.height / sample.displayHeight);
        const width = sample.displayWidth * scale, height = sample.displayHeight * scale;
        sample.draw(canvas.getContext('2d'), (canvas.width-width)/2, (canvas.height-height)/2, width, height);
      }
      return canvas;
    }

    async function drawStrip() {
      if (!sink || closed || drawing || exporting || requestedFrames === shownFrames) return;
      drawing = true;
      try {
        while (!closed && !exporting && requestedFrames !== shownFrames) {
          const count = requestedFrames;
          let frames = recentStrips.get(count);
          if (!frames) {
            frames = [];
            for (let index = 0; index < count; index++) {
              const sample = await sink.getSample(model.duration * (index + .5) / count);
              try {
                if (closed || exporting || requestedFrames !== count) break;
                frames.push(renderFrame(sample));
              } finally { sample?.close(); }
            }
            if (frames.length !== count) continue;
          }
          recentStrips.delete(count);
          recentStrips.set(count, frames);
          if (recentStrips.size > 2) recentStrips.delete(recentStrips.keys().next().value);
          film.replaceChildren(...frames);
          shownFrames = count;
        }
      } catch {
        // Preserve the last complete strip if video decoding is interrupted.
      } finally { drawing = false; }
    }

    function paintWaveform() {
      if (!waveform || !waveformBuckets?.length) return;
      const w = Math.max(240, Math.round(timeline.clientWidth || 640));
      const h = 34;
      if (waveform.width !== w) waveform.width = w;
      if (waveform.height !== h) waveform.height = h;
      const ctx = waveform.getContext('2d');
      ctx.clearRect(0, 0, w, h);
      const count = waveformBuckets.length;
      const step = w / count;
      const barWidth = Math.max(1.5, step * 0.68);
      const accent = getComputedStyle(dialog).getPropertyValue('--accent').trim() || '#c4b5fd';
      ctx.fillStyle = accent;
      for (let i = 0; i < count; i++) {
        const amp = Math.max(0.08, Math.min(1, waveformBuckets[i]));
        const barH = amp * (h - 4);
        ctx.fillRect(i * step, h - barH, barWidth, barH);
      }
    }

    async function loadWaveform() {
      if (!audioTrack || !media?.AudioBufferSink || !waveform || closed || exporting) {
        if (waveform) waveform.hidden = true;
        return;
      }
      try {
        if (!await audioTrack.canDecode()) {
          waveform.hidden = true;
          return;
        }
        const bucketCount = 140;
        const timestamps = Array.from({length: bucketCount}, (_, i) => model.duration * (i + 0.5) / bucketCount);
        const audioSink = new media.AudioBufferSink(audioTrack);
        const buckets = new Array(bucketCount).fill(0);
        let idx = 0;
        for await (const result of audioSink.buffersAtTimestamps(timestamps)) {
          if (closed || exporting) break;
          if (result?.buffer) {
            const ch = result.buffer.getChannelData(0);
            let peak = 0;
            const stride = Math.max(1, Math.floor(ch.length / 48));
            for (let s = 0; s < ch.length; s += stride) {
              const abs = Math.abs(ch[s]);
              if (abs > peak) peak = abs;
            }
            buckets[idx] = peak;
          }
          idx++;
        }
        if (closed || !buckets.some(v => v > 0.001)) {
          waveform.hidden = true;
          return;
        }
        const maxPeak = Math.max(0.05, ...buckets);
        waveformBuckets = buckets.map(v => v / maxPeak);
        waveform.hidden = false;
        paintWaveform();
      } catch {
        if (waveform) waveform.hidden = true;
      }
    }

    function paintTimeline() {
      const ticks = [], markers = new Map();
      for (let index = 0; index < 5; index++) {
        const label = document.createElement('span');
        label.style.left = index * 25 + '%';
        label.textContent = formatTime(model.duration * index / 4);
        ticks.push(label);
      }
      find('.clip-ruler').replaceChildren(...ticks);
      for (const bookmark of clip.bookmarks || []) {
        const seconds = bookmark?.seconds;
        if (!Number.isFinite(seconds) || seconds < 0 || seconds > model.duration) continue;
        momentPicker.add(new Option(momentPicker.options.length + ' · ' + formatTime(seconds), String(seconds)));
        // Cluster nearby visual ticks while keeping each moment in the picker.
        const bucket = Math.floor(100 * seconds / model.duration);
        if (!markers.has(bucket)) {
          const marker = document.createElement('span');
          marker.style.left = percent(seconds);
          markers.set(bucket, marker);
        }
      }
      momentPicker.parentElement.hidden = !markers.size;
      find('.clip-moment-ticks').replaceChildren(...markers.values());
    }

    function zoomTimeline() {
      const playheadX = timeline.clientWidth * video.currentTime / model.duration - scroll.scrollLeft;
      timeline.style.width = 100 * Number(zoom.value) + '%';
      if (playheadX >= 0 && playheadX <= scroll.clientWidth) {
        scroll.scrollLeft = timeline.clientWidth * video.currentTime / model.duration - playheadX;
      } else exposeTime(video.currentTime);
      fit.disabled = zoom.value === '1';
      clearTimeout(zoomTimer);
      zoomTimer = setTimeout(() => {
        requestedFrames = Math.min(48, 12 * Number(zoom.value));
        void drawStrip();
      }, 200);
    }

    function changeBoundary(which, value) {
      const gap = Math.min(.001, model.duration);
      const limit = which === 'start' ? Number(end.value || model.duration) - gap : Number(start.value) + gap;
      const next = which === 'start' ? Math.min(value, limit) : Math.max(value, limit);
      (which === 'start' ? start : end).value = Number(clamp(next).toFixed(6));
      paintSelection();
    }

    function markAtTime(which, time = video.currentTime) {
      const current = clamp(time);
      if (which === 'start' && current >= Number(end.value)) end.value = Number(model.duration.toFixed(6));
      if (which === 'end' && current <= Number(start.value)) start.value = 0;
      pausePreview();
      changeBoundary(which, current);
    }

    function timeAtX(x) {
      const rect = timeline.getBoundingClientRect();
      return rect.width ? clamp((x - rect.left) / rect.width * model.duration) : video.currentTime;
    }

    function applyPointer() {
      if (!drag || closed) return;
      const time = timeAtX(drag.x);
      if (drag.boundary) changeBoundary(drag.boundary, time);
      else seek(time, false);
    }

    timeline.addEventListener('pointerdown', event => {
      if (event.button !== 0 || drag || !model || exporting) return;
      const handle = event.target.closest('[data-handle]');
      if (event.pointerType === 'touch' && !handle) return;
      event.preventDefault();
      (handle || timeline).focus({preventScroll: true});
      pausePreview();
      drag = {id: event.pointerId, x: event.clientX, boundary: handle?.dataset.handle};
      timeline.setPointerCapture(event.pointerId);
      applyPointer();
    });
    timeline.addEventListener('pointermove', event => {
      if (hoverTime && model && event.pointerType !== 'touch') {
        const at = timeAtX(event.clientX);
        hoverTime.textContent = formatTime(at);
        hoverTime.style.left = percent(at);
        hoverTime.hidden = false;
      }
      if (drag?.id !== event.pointerId) return;
      drag.x = event.clientX;
      if (!pointerFrame) pointerFrame = requestAnimationFrame(() => {
        pointerFrame = 0;
        applyPointer();
      });
    });
    timeline.addEventListener('pointerleave', () => {
      if (hoverTime) hoverTime.hidden = true;
    });
    function endDrag(event) {
      if (drag?.id !== event.pointerId) return;
      if (event.type === 'pointerup') {
        drag.x = event.clientX;
        applyPointer();
      }
      cancelAnimationFrame(pointerFrame);
      pointerFrame = 0;
      drag = null;
    }
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) timeline.addEventListener(type, endDrag);
    timeline.addEventListener('click', event => {
      if (event.pointerType !== 'touch' || !model || exporting || event.target.closest('[data-handle]')) return;
      pausePreview();
      seek(timeAtX(event.clientX));
    });

    function jumpCut(direction) {
      const boundaries = [...new Set(model.ranges.flatMap(range => [range.start, range.end]))];
      const current = video.currentTime;
      const next = direction > 0
        ? boundaries.find(seconds => seconds > current + .001)
        : boundaries.findLast(seconds => seconds < current - .001);
      if (next !== undefined) {
        pausePreview();
        seek(next);
      }
    }

    dialog.addEventListener('keydown', event => {
      if (!model || exporting || writingDraft || event.defaultPrevented || event.isComposing) return;
      const key = event.key.toLowerCase();
      if (key === 's' && (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey) {
        event.preventDefault();
        if (!event.repeat && !draftButton.hidden && draftButton.dataset.action === 'save') void persistDraft();
        return;
      }
      if (event.target.closest('input, select, textarea, [contenteditable], video, [aria-haspopup="listbox"], .desktop-select-menu')) return;
      const direction = key === 'arrowleft' ? -1 : key === 'arrowright' ? 1 : 0;
      if ((event.ctrlKey || event.metaKey) && key === 'z') edit(() => event.shiftKey ? model.redo() : model.undo());
      else if (direction && event.altKey) jumpCut(direction);
      else if (event.ctrlKey || event.metaKey || event.altKey) return;
      else if (direction && event.target.matches('[data-handle]')) {
        const which = event.target.dataset.handle;
        changeBoundary(which, Number((which === 'start' ? start : end).value) + direction * (event.shiftKey ? .1 : .01));
      } else if (direction) void step(direction);
      else if ((key === 'home' || key === 'end') && event.target === timeline) {
        pausePreview();
        seek(key === 'home' ? 0 : model.duration);
      } else if (key === 'i' || key === 'o') markAtTime(key === 'i' ? 'start' : 'end');
      else if (key === 's') control('split').click();
      else if (key === 'j') seek(video.currentTime - 5);
      else if (key === 'l') seek(video.currentTime + 5);
      else if (key === 'delete') control('remove').click();
      else if (event.code === 'Space' && !event.target.closest('button')) {
        if (!video.paused) pausePreview();
        else void play('edit');
      } else return;
      event.preventDefault();
    });

    function setBusy() {
      const busy = !!exporting || writingDraft;
      for (const element of editable) element.disabled = busy;
      save.disabled = busy;
      closeButton.textContent = exporting ? 'Cancel export' : 'Close';
      closeButton.disabled = committing || writingDraft;
      video.controls = !busy;
      if (!busy) {
        fit.disabled = zoom.value === '1';
        paintCuts();
      }
      updateFraming();
      if (exporting && !committing) closeButton.focus({preventScroll: true});
    }

    async function exportVideo() {
      if (!model || exporting || writingDraft) return;
      const ranges = OrbitClipCuts.validate(model.ranges, model.duration);
      const muteAudio = mute.checked;
      const exportFraming = framing;
      const exportVolume = Number(volumeInput.value) / 100;
      const exportFadeIn = Number(fadeInSelect.value);
      const exportFadeOut = Number(fadeOutSelect.value);
      const exportQuality = qualitySelect.value;
      const operation = new AbortController();
      exporting = operation;
      pausePreview();
      setBusy();
      progress.value = 0;
      progress.hidden = false;
      status.textContent = 'Preparing export…';
      let job, exportInput, output;
      try {
        job = await orbit.beginClipExport(clip.name);
        if (!job) {
          status.textContent = 'Export cancelled.';
          return;
        }
        operation.signal.throwIfAborted();
        exportInput = mediaInput(media, job);
        output = new media.Output({
          format: new media.Mp4OutputFormat({fastStart: 'fragmented'}),
          target: new media.StreamTarget(new WritableStream({
            write: ({data, position}) => orbit.writeClipExport(job.id, data, position)
          }), {chunked: true, chunkSize: 1024 * 1024})
        });
        const {renderCuts} = await import('./clip-export-render.mjs');
        await renderCuts({m: media, input: exportInput, output, ranges, signal: operation.signal, mute: muteAudio,
          framing: exportFraming, volume: exportVolume, fadeIn: exportFadeIn, fadeOut: exportFadeOut, quality: exportQuality,
          onProgress(value) {
            progress.value = value;
            const message = 'Exporting ' + Math.round(value * 100) + '%';
            if (!operation.signal.aborted && status.textContent !== message) status.textContent = message;
          }
        });
        operation.signal.throwIfAborted();
        committing = true;
        closeButton.disabled = true;
        await orbit.finishClipExport(job.id, true);
        job = null;
        closeBaseline = editSnapshot();
        progress.value = 1;
        status.textContent = 'Video exported. The original is unchanged.';
      } catch (error) {
        status.textContent = operation.signal.aborted ? 'Export cancelled. Your edit is kept.' : error.message;
      } finally {
        if (output && !['finalized', 'canceled'].includes(output.state)) await output.cancel().catch(() => {});
        exportInput?.dispose();
        if (job) await orbit.finishClipExport(job.id, false).catch(() => {});
        exporting = null;
        committing = false;
        closeButton.disabled = false;
        progress.hidden = true;
        setBusy();
        void drawStrip();
      }
    }

    function applyDraft(edit) {
      const nextModel = new OrbitClipCuts.Cuts(model.duration);
      if (edit) nextModel.ranges = OrbitClipCuts.validate(edit.ranges, model.duration);
      model = nextModel;
      mute.checked = edit?.mute ?? false;
      volumeInput.value = String(Math.round((Number.isFinite(edit?.volume) ? edit.volume : 1) * 100));
      fadeInSelect.value = String(edit?.fadeIn ?? 0);
      fadeOutSelect.value = String(edit?.fadeOut ?? 0);
      qualitySelect.value = edit?.quality ?? 'high';
      frameRatio.value = edit?.ratio ?? 'original';
      frameFit.value = edit?.fit ?? 'contain';
      syncAudioPreview();
      updateFraming();
      const first = model.ranges[0];
      setSelection(first.start, first.end);
      seek(first.start);
      paintCuts();
    }

    async function persistDraft({remove = false, closeAfter = false} = {}) {
      if (!model || draftError || writingDraft || exporting) return;
      const next = remove ? null : editState();
      writingDraft = true;
      pausePreview();
      setBusy();
      status.textContent = remove ? 'Deleting draft…' : 'Saving draft…';
      let completed = false;
      try {
        await orbit.writeClipDraft(clip.name, inspection.source, next);
        storedDraft = next ? JSON.stringify(next) : undefined;
        if (remove) applyDraft(null);
        closeBaseline = editSnapshot();
        status.textContent = remove ? 'Draft deleted.' : 'Draft saved.';
        window.dispatchEvent(new CustomEvent('orbit:clip-draft', {detail: {name: clip.name, hasDraft: !!next}}));
        completed = true;
      } catch (error) {
        status.textContent = error.message || 'Could not save the draft. Try again.';
      } finally {
        writingDraft = false;
        setBusy();
        if (completed && closeAfter) close(true);
        else (draftButton.hidden || closeAfter ? closeButton : draftButton).focus({preventScroll: true});
      }
    }

    function confirmDraftAction(removeSaved = false) {
      if (confirmation) return;
      confirmation = document.createElement('dialog');
      confirmation.className = 'installation-dialog clip-delete-dialog clip-draft-confirm orbit-compact-confirm';
      confirmation.setAttribute('aria-labelledby', 'clip-draft-confirm-title');
      confirmation.innerHTML = `<div class="modal-header"><h2 id="clip-draft-confirm-title">${removeSaved ? 'Delete saved draft?' : 'Save changes before closing?'}</h2></div>
        <div class="installation-body"><p>${removeSaved ? 'This clears the edit for this clip. The original recording stays in Clips.'
          : storedDraft ? 'Discarding these changes keeps your last saved draft.' : 'Save a draft to continue editing this clip later.'}</p></div>
        <div class="installation-footer">
          <button type="button" class="subtle-button" data-stay>${removeSaved ? 'Keep draft' : 'Keep editing'}</button>
          <button type="button" class="${removeSaved || draftError ? 'primary-button game-close-danger' : 'subtle-button game-close-danger'}" data-discard>${removeSaved ? 'Delete draft' : 'Discard changes'}</button>
          ${removeSaved || draftError ? '' : '<button type="button" class="primary-button" data-save-close>Save and close</button>'}
        </div>`;
      const stay = confirmation.querySelector('[data-stay]');
      function dismiss() {
        confirmation.close();
        confirmation.remove();
        confirmation = null;
        (removeSaved ? draftButton : closeButton).focus({preventScroll: true});
      }
      stay.onclick = dismiss;
      confirmation.addEventListener('cancel', event => {event.preventDefault();dismiss();});
      confirmation.querySelector('[data-discard]').onclick = () => {
        dismiss();
        if (removeSaved) void persistDraft({remove: true});
        else close(true);
      };
      const saveAndClose = confirmation.querySelector('[data-save-close]');
      if (saveAndClose) saveAndClose.onclick = () => {dismiss();void persistDraft({closeAfter: true});};
      document.body.append(confirmation);
      confirmation.showModal();
      OrbitFX.open(confirmation);
      stay.focus({preventScroll: true});
    }

    function close(force = false) {
      if (closed || committing || writingDraft) return;
      if (exporting) {
        status.textContent = 'Cancelling…';
        exporting.abort();
        return;
      }
      if (!force && originalEdit && editSnapshot() !== closeBaseline) {
        confirmDraftAction();
        return;
      }
      closed = true;
      clearTimeout(zoomTimer);
      cancelFrame();
      cancelAnimationFrame(pointerFrame);
      recentStrips.clear();
      film.replaceChildren();
      video.pause();
      video.removeAttribute('src');
      video.load();
      input?.dispose();
      if (inspection) void orbit.closeClipInspection(inspection.id).catch(() => {});
      dialog.close();
      dialog.remove();
      active = false;
      editorMenu = null;
      if (origin?.matches('[data-clip-resume]') && (origin.hidden || !origin.isConnected)) {
        window.OrbitClips?.focusClip(clip.name);
      } else if (origin?.isConnected) origin.focus({preventScroll: true});
    }

    video.onplay = () => {syncPlaybackButtons();cancelFrame();scheduleFrame();};
    video.onpause = () => {cancelFrame();syncPlaybackButtons();updatePosition();};
    video.onseeked = updatePosition;
    video.ontimeupdate = () => {if (!frameRequest) tick();};
    video.onended = () => {
      if (playbackMode === 'selection' && loopRange) {
        seek(loopRange.start, false);
        void video.play().catch(() => pausePreview());
      } else pausePreview();
    };
    playToggle.onclick = () => {
      if (!model || exporting) return;
      if (!video.paused) pausePreview();
      else {
        playbackMode = null;
        loopRange = null;
        void video.play().catch(() => {});
      }
    };
    preview.onclick = () => void play('edit');
    loop.onclick = () => void play('selection');
    speedSelect.onchange = () => {
      video.playbackRate = Number(speedSelect.value) || 1;
      syncStageBadge();
    };
    control('snapshot').onclick = () => {
      if (!video.videoWidth || !video.videoHeight) {
        status.textContent = 'Wait for a video frame before saving a snapshot.';
        return;
      }
      try {
        const snap = document.createElement('canvas');
        snap.width = video.videoWidth;
        snap.height = video.videoHeight;
        snap.getContext('2d').drawImage(video, 0, 0, snap.width, snap.height);
        snap.toBlob(blob => {
          if (!blob) {
            status.textContent = 'Could not capture this frame.';
            return;
          }
          const url = URL.createObjectURL(blob);
          const link = document.createElement('a');
          link.href = url;
          link.download = ((clip.gameTitle || clip.name || 'orbit-clip').replace(/[^\w.-]+/g, '-')) + '-frame.png';
          link.click();
          setTimeout(() => URL.revokeObjectURL(url), 1000);
          status.textContent = 'Frame snapshot saved.';
        }, 'image/png');
      } catch {
        status.textContent = 'Could not capture a snapshot from this video.';
      }
    };
    zoom.oninput = () => {
      zoomTimeline();
      paintWaveform();
    };
    fit.onclick = () => {
      zoom.value = 1;
      zoomTimeline();
      paintWaveform();
      zoom.focus({preventScroll: true});
    };
    for (const button of workspace.querySelectorAll('[data-jump-sec]')) {
      button.onclick = () => {
        if (!model) return;
        pausePreview();
        seek(video.currentTime + Number(button.dataset.jumpSec));
      };
    }
    for (const button of workspace.querySelectorAll('[data-goto]')) {
      button.onclick = () => {
        if (!model) return;
        pausePreview();
        seek(button.dataset.goto === 'start' ? Number(start.value) : Number(end.value));
      };
    }
    momentPicker.onchange = () => {
      if (momentPicker.value === '') return;
      pausePreview();
      seek(Number(momentPicker.value));
    };
    frameRatio.onchange = frameFit.onchange = qualitySelect.onchange = updateFraming;
    mute.onchange = () => { syncAudioPreview(); syncDraftControl(); };
    volumeInput.oninput = () => { syncAudioPreview(); syncDraftControl(); };
    fadeInSelect.onchange = fadeOutSelect.onchange = () => { syncStageBadge(); syncDraftControl(); };
    control('frame-reset').onclick = () => {
      frameRatio.value = 'original';
      frameFit.value = 'contain';
      qualitySelect.value = 'high';
      updateFraming();
      const focus = frameRatio.hidden ? frameRatio.nextElementSibling : frameRatio;
      focus?.focus({preventScroll: true});
    };
    control('split').onclick = () => edit(() => model.split(video.currentTime),'Place the playhead inside a retained section to split it.');
    control('remove').onclick = () => edit(() => {const {start, end} = readSelection();return model.remove(start, end);});
    control('keep').onclick = () => edit(() => {const {start, end} = readSelection();return model.keep(start, end);});
    control('undo').onclick = () => edit(() => model.undo());
    control('redo').onclick = () => edit(() => model.redo());
    control('reset').onclick = () => edit(() => {setSelection(0, model.duration);return model.keep(0, model.duration);});
    for (const field of [start,end]) field.oninput = () => {if (model) {pausePreview();paintSelection();}};
    for (const button of workspace.querySelectorAll('[data-step]')) button.onclick = () => void step(Number(button.dataset.step));
    for (const button of workspace.querySelectorAll('[data-mark]')) button.onclick = () => markAtTime(button.dataset.mark);
    chips.onclick = event => {
      const drop = event.target.closest('[data-drop-section]');
      if (drop && !exporting) {
        event.stopPropagation();
        const range = model.ranges[Number(drop.dataset.dropSection)];
        if (range && model.ranges.length > 1) edit(() => model.remove(range.start, range.end));
        return;
      }
      const button = event.target.closest('[data-section]');
      if (!button || exporting) return;
      selectSection(model.ranges[Number(button.dataset.section)]);
    };
    save.onclick = () => void exportVideo().catch(error => {status.textContent = error.message;});
    draftButton.onclick = () => {
      if (draftButton.dataset.action === 'delete') confirmDraftAction(true);
      else void persistDraft();
    };
    closeButton.onclick = () => close();
    dialog.addEventListener('cancel', event => {event.preventDefault();close();});

    for (const element of editable) element.disabled = true;
    document.body.append(dialog);
    dialog.showModal();
    OrbitFX.open(dialog);
    try {
      const url = await orbit.clipMedia(clip.name);
      if (closed) return;
      video.src = url;
      const opened = await orbit.inspectClipExport(clip.name);
      if (closed) {
        await orbit.closeClipInspection(opened.id);
        return;
      }
      inspection = opened;
      const draftRequest = orbit.readClipDraft(clip.name, opened.source)
        .then(edit => ({edit}), () => ({failed: true}));
      media = await import('../../node_modules/mediabunny/dist/bundles/mediabunny.min.mjs');
      if (closed) return;
      input = mediaInput(media, inspection);
      const [duration, track, primaryAudio] = await Promise.all([
        input.computeDuration(),
        input.getPrimaryVideoTrack(),
        input.getPrimaryAudioTrack().catch(() => null)
      ]);
      if (closed) return;
      if (!track || !Number.isFinite(duration) || duration <= 0) throw Error('This recording has no readable video.');
      audioTrack = primaryAudio;
      sourceSize = await Promise.all([track.getDisplayWidth(), track.getDisplayHeight()]);
      if (closed) return;
      const {edit: draft, failed} = await draftRequest;
      if (closed) return;
      model = new OrbitClipCuts.Cuts(duration);
      originalEdit = editSnapshot();
      draftError = failed || draft && Math.abs(draft.duration - duration) > .000001;
      sink = new media.VideoSampleSink(track);
      for (const handle of handles) {
        handle.setAttribute('aria-valuemin', '0');
        handle.setAttribute('aria-valuemax', String(duration));
      }
      if (draft && !draftError) {
        try {
          applyDraft(draft);
          storedDraft = editSnapshot();
        } catch {
          draftError = true;
        }
      }
      if (!storedDraft) setSelection(0, duration);
      syncAudioPreview();
      closeBaseline = editSnapshot();
      paintTimeline();
      setBusy();
      status.textContent = draftError ? 'Could not restore the saved draft. You can still edit and export.'
        : storedDraft ? 'Draft restored.' : 'Original recording stays unchanged.';
      workspace.dataset.popupLoading = 'false';
      updatePosition();
      void drawStrip();
      void loadWaveform();
    } catch (error) {
      if (!closed) {
        workspace.dataset.popupLoading = 'false';
        status.textContent = error.message;
      }
    }
  }

  window.OrbitClipExport = {open, menu: (target, point) => editorMenu?.(target, point)};
})();
