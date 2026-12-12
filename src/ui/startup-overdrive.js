/* Expressive finite Overdrive choreography: blazing vermilion hanko seal, continuous tapered wet sumi-e ink calligraphy sweeps, 3D origami fleet, gold leaf (kinpaku), and electric diagonal katana-light cleave. Zero external assets. */
(() => {
  function play(root, { reduced = false, duration = 6200 } = {}) {
    const stage = document.createElement('div');
    stage.className = 'startup-overdrive';
    stage.setAttribute('aria-hidden', 'true');
    const canvas = document.createElement('canvas');
    const brand = document.createElement('div');
    brand.className = 'overdrive-brand';
    brand.innerHTML =
      '<span class="overdrive-mark">' +
      OrbitStartup.logoSvg('overdrive-logo') +
      '</span><div class="overdrive-wordmark">Orbit</div>';
    stage.append(canvas, brand);
    root.prepend(stage);

    const ctx = canvas.getContext('2d', { alpha: false });
    if (!ctx) {
      return { stop() { stage.remove(); }, renderFrame() {}, release() { stage.remove(); } };
    }

    let width = 1;
    let height = 1;
    let scale = 1;
    let frame = 0;
    let stopped = false;
    let lastP = reduced ? 0.86 : 0;
    const started = performance.now();

    const clamp = (n) => Math.max(0, Math.min(1, n));
    const smooth = (n) => {
      const t = clamp(n);
      return t * t * (3 - 2 * t);
    };
    const easeOut = (n) => 1 - (1 - clamp(n)) ** 3;
    const mix = (a, b, t) => a + (b - a) * clamp(t);

    let seed = 88321;
    const rand = () => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 4294967296;
    };

    // Sweeping calligraphic brush ribbons curving cleanly above & below center seal so Orbit wordmark pops unmistakably
    const strokes = [
      { start: 0.04, len: 0.25, p0: [0.04, 0.80], p1: [0.32, 0.68], p2: [0.68, 0.88], p3: [0.96, 0.66], w: 0.044, fill: '#d81b44', glow: 'rgba(255,68,96,0.45)', hairline: '#ffd578' },
      { start: 0.12, len: 0.24, p0: [0.94, 0.22], p1: [0.64, 0.10], p2: [0.34, 0.26], p3: [0.06, 0.14], w: 0.040, fill: '#fff3db', glow: 'rgba(255,214,120,0.42)', hairline: '#ff3058' },
      { start: 0.20, len: 0.24, p0: [0.06, 0.62], p1: [0.22, 0.82], p2: [0.78, 0.78], p3: [0.95, 0.56], w: 0.018, fill: '#40eeff', glow: 'rgba(56,238,255,0.52)', hairline: '#ffffff' },
    ];

    const splatters = Array.from({ length: 48 }, (_, i) => ({
      x: 0.08 + rand() * 0.84,
      y: 0.10 + rand() * 0.78,
      r: 1.5 + rand() * 5.0,
      start: 0.08 + (i / 48) * 0.45,
      tint: i % 4 === 0 ? 'rgba(255,212,110,0.92)' : i % 3 === 0 ? 'rgba(232,34,68,0.88)' : 'rgba(12,9,15,0.94)',
    }));

    const origamis = Array.from({ length: 14 }, (_, i) => {
      const ang = (i / 14) * Math.PI * 2;
      return {
        baseAng: ang,
        orbitR: 0.23 + (i % 3) * 0.115,
        speed: (i % 2 === 0 ? 1 : -1) * (1.25 + rand() * 0.65),
        tilt: (rand() - 0.5) * 0.9,
        scale: 0.82 + rand() * 0.55,
        trailTint: i % 3 === 0 ? '56,236,255' : i % 2 === 0 ? '255,212,112' : '255,58,92',
      };
    });

    const goldLeaf = Array.from({ length: 72 }, () => ({
      x: rand(),
      y: rand(),
      vx: 0.08 + rand() * 0.14,
      vy: -0.05 + (rand() - 0.5) * 0.08,
      w: 3.5 + rand() * 5.8,
      h: 2.0 + rand() * 3.8,
      spin: rand() * Math.PI * 2,
      spinRate: 4 + rand() * 8,
      bright: 0.62 + rand() * 0.38,
    }));

    function bezierPt(p0, p1, p2, p3, t) {
      const u = 1 - t;
      return [
        u * u * u * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t * t * t * p3[0],
        u * u * u * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t * t * t * p3[1],
      ];
    }

    // Continuous smooth opaque brush ribbon (rich saturated solid paint + soft halo, zero hollow outlines!)
    function drawBrushStroke(s, p, minDim) {
      const prog = easeOut((p - s.start) / s.len);
      if (prog <= 0.01) return;

      const steps = 48;
      const center = [];
      for (let i = 0; i <= steps; i++) {
        const t = (i / steps) * prog;
        const pt = bezierPt(s.p0, s.p1, s.p2, s.p3, t);
        center.push([pt[0] * width, pt[1] * height, t]);
      }

      const leftPts = [];
      const rightPts = [];
      for (let i = 0; i < center.length; i++) {
        const prev = center[Math.max(0, i - 1)];
        const next = center[Math.min(center.length - 1, i + 1)];
        const dx = next[0] - prev[0];
        const dy = next[1] - prev[1];
        const len = Math.hypot(dx, dy) || 1;
        const nx = -dy / len;
        const ny = dx / len;
        const localT = center[i][2] / Math.max(0.01, prog);
        const taper = Math.sin(clamp(localT) * Math.PI) ** 0.72;
        const hw = minDim * s.w * 0.5 * (0.04 + 0.96 * taper);
        leftPts.push([center[i][0] + nx * hw, center[i][1] + ny * hw]);
        rightPts.push([center[i][0] - nx * hw, center[i][1] - ny * hw]);
      }

      ctx.save();
      ctx.beginPath();
      leftPts.forEach((pt, idx) => {
        if (idx === 0) ctx.moveTo(pt[0], pt[1]);
        else ctx.lineTo(pt[0], pt[1]);
      });
      for (let i = rightPts.length - 1; i >= 0; i--) {
        ctx.lineTo(rightPts[i][0], rightPts[i][1]);
      }
      ctx.closePath();

      // Soft luminous atmospheric brush bloom
      ctx.strokeStyle = s.glow;
      ctx.lineWidth = 6.5;
      ctx.globalAlpha = 0.34 * prog;
      ctx.stroke();

      // Rich solid painted calligraphic core
      ctx.fillStyle = s.fill;
      ctx.globalAlpha = 0.88 * prog;
      ctx.fill();

      // Fine trailing highlight bristle line along spine
      ctx.beginPath();
      center.forEach((pt, idx) => {
        if (idx === 0) ctx.moveTo(pt[0], pt[1]);
        else ctx.lineTo(pt[0], pt[1]);
      });
      ctx.strokeStyle = s.hairline;
      ctx.lineWidth = 1.4;
      ctx.globalAlpha = 0.44 * prog;
      ctx.stroke();
      ctx.restore();
    }

    function drawOrigami(cx, cy, heading, bank, size, alpha) {
      if (alpha <= 0.01) return;
      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(heading);
      const wingSpan = size * (0.72 + 0.28 * Math.cos(bank));
      const foldTilt = Math.sin(bank) * size * 0.28;

      ctx.beginPath();
      ctx.moveTo(size * 0.98, 0);
      ctx.lineTo(-size * 0.60, -wingSpan * 0.98);
      ctx.lineTo(-size * 0.16, -foldTilt * 0.12);
      ctx.closePath();
      ctx.fillStyle = `rgba(255,248,236,${alpha})`;
      ctx.fill();
      ctx.strokeStyle = `rgba(255,212,110,${alpha * 0.90})`;
      ctx.lineWidth = 1.15;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(size * 0.98, 0);
      ctx.lineTo(-size * 0.60, wingSpan * 0.90);
      ctx.lineTo(-size * 0.16, -foldTilt * 0.12);
      ctx.closePath();
      ctx.fillStyle = `rgba(224,36,68,${alpha * 0.95})`;
      ctx.fill();
      ctx.strokeStyle = `rgba(255,212,110,${alpha * 0.78})`;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(size * 0.98, 0);
      ctx.lineTo(-size * 0.36, -foldTilt * 0.35);
      ctx.lineTo(-size * 0.16, -foldTilt * 0.12);
      ctx.closePath();
      ctx.fillStyle = `rgba(255,222,138,${alpha * 0.96})`;
      ctx.fill();
      ctx.restore();
    }

    function drawHalftoneRing(cx, cy, r, dots, dotR, color, alpha, rot) {
      if (alpha <= 0.01 || r <= 2) return;
      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(rot);
      ctx.fillStyle = color;
      ctx.globalAlpha = alpha;
      for (let i = 0; i < dots; i++) {
        const a = (i / dots) * Math.PI * 2;
        ctx.beginPath();
        ctx.arc(Math.cos(a) * r, Math.sin(a) * r, dotR, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
    }

    function draw(rawP) {
      const p = clamp(rawP);
      lastP = p;
      const minDim = Math.min(width, height);
      const cx = width * 0.5;
      const brandY = height <= 420 ? height * 0.44 : height * 0.45;

      const discBloom = easeOut(p / 0.28);
      const slashProg = clamp((p - 0.57) / 0.14);
      const slashImpact = Math.sin(clamp((p - 0.575) / 0.11) * Math.PI);
      const settleGlow = smooth((p - 0.62) / 0.22);

      // 1. High-Contrast Obsidian & Crimson Dusk Ink Field
      const bg = ctx.createRadialGradient(cx, brandY, minDim * 0.04, cx, brandY, Math.max(width, height) * 0.78);
      bg.addColorStop(0, `rgb(${Math.round(mix(32, 62, discBloom * 0.7 + slashImpact * 0.3))},${Math.round(mix(12, 16, discBloom))},${Math.round(mix(18, 28, discBloom))})`);
      bg.addColorStop(0.5, '#110910');
      bg.addColorStop(1, '#060508');
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, width, height);

      // Architectural diagonal gold/crimson silkscreen frame stripes on distant corners
      ctx.save();
      ctx.strokeStyle = `rgba(255,212,110,${0.12 + discBloom * 0.10})`;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(0, height * 0.22);
      ctx.lineTo(width * 0.22, 0);
      ctx.moveTo(width * 0.78, height);
      ctx.lineTo(width, height * 0.78);
      ctx.stroke();
      ctx.restore();

      // Blazing Vermilion Hanko Crest Disc
      const discR = minDim * mix(0.08, 0.255, discBloom) * (1 - slashImpact * 0.05);
      if (discR > 2) {
        const dg = ctx.createRadialGradient(cx, brandY, discR * 0.2, cx, brandY, discR * 1.15);
        dg.addColorStop(0, `rgba(242,36,68,${0.88 * discBloom})`);
        dg.addColorStop(0.84, `rgba(182,20,48,${0.84 * discBloom})`);
        dg.addColorStop(1, 'rgba(120,10,30,0)');
        ctx.fillStyle = dg;
        ctx.beginPath();
        ctx.arc(cx, brandY, discR * 1.05, 0, Math.PI * 2);
        ctx.fill();

        ctx.strokeStyle = `rgba(255,212,112,${0.54 * discBloom})`;
        ctx.lineWidth = 2.1;
        ctx.beginPath();
        ctx.arc(cx, brandY, discR * 0.92, -p * 0.7, Math.PI * 1.55 - p * 0.7);
        ctx.stroke();
      }

      // 2. Smooth Continuous Wet Sumi-e Brush Sweeps + Splatters
      for (const s of strokes) {
        drawBrushStroke(s, p, minDim);
      }
      ctx.save();
      for (const sp of splatters) {
        const sa = easeOut((p - sp.start) / 0.12);
        if (sa <= 0.01) continue;
        ctx.fillStyle = sp.tint;
        ctx.globalAlpha = sa * 0.88;
        ctx.beginPath();
        ctx.arc(sp.x * width, sp.y * height, sp.r * (0.6 + 0.4 * sa), 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();

      // 3. Graphic Halftone Shockwave Rings
      const ringGrow = easeOut((p - 0.16) / 0.44);
      if (ringGrow > 0.01) {
        drawHalftoneRing(cx, brandY, minDim * (0.28 + ringGrow * 0.14), 36, 2.3, '#ffd470', 0.36 * ringGrow, p * 0.9);
        drawHalftoneRing(cx, brandY, minDim * (0.37 + slashImpact * 0.06), 48, 1.8, '#38e8ff', 0.28 * (ringGrow * 0.7 + slashImpact * 0.5), -p * 0.75);
      }

      // 4. Sweeping 3D-Projected Origami Fleet & Glowing Flight Trails
      const origamiVis = smooth((p - 0.18) / 0.16);
      if (origamiVis > 0.01) {
        ctx.save();
        for (const o of origamis) {
          const theta = o.baseAng + p * o.speed * 3.1;
          const compress = 1 - slashImpact * 0.20;
          const rX = minDim * o.orbitR * 1.48 * compress;
          const rY = minDim * o.orbitR * 0.88 * compress;
          const ox = cx + Math.cos(theta) * rX;
          const oy = brandY + Math.sin(theta) * rY;
          const heading = Math.atan2(Math.cos(theta) * rY, -Math.sin(theta) * rX) + (o.speed > 0 ? 0 : Math.PI);

          ctx.beginPath();
          for (let k = 0; k <= 12; k++) {
            const backTheta = theta - (o.speed > 0 ? 1 : -1) * (k / 12) * 0.44;
            const tx = cx + Math.cos(backTheta) * rX;
            const ty = brandY + Math.sin(backTheta) * rY;
            if (k === 0) ctx.moveTo(tx, ty);
            else ctx.lineTo(tx, ty);
          }
          ctx.strokeStyle = `rgba(${o.trailTint},${0.36 * origamiVis})`;
          ctx.lineWidth = 1.7;
          ctx.stroke();

          drawOrigami(
            ox,
            oy,
            heading,
            p * 8 + o.tilt * 3,
            minDim * 0.023 * o.scale,
            origamiVis * 0.96
          );
        }
        ctx.restore();
      }

      // 5. Tumbling Metallic Gold-Leaf Flakes (Kinpaku)
      ctx.save();
      ctx.globalCompositeOperation = 'lighter';
      for (const g of goldLeaf) {
        const gx = ((g.x + g.vx * p + 1) % 1) * width;
        const gy = ((g.y + g.vy * p + 1) % 1) * height;
        const spin = g.spin + p * g.spinRate;
        const sheen = 0.35 + 0.65 * Math.abs(Math.cos(spin));
        ctx.save();
        ctx.translate(gx, gy);
        ctx.rotate(spin * 0.4);
        ctx.fillStyle = sheen > 0.82
          ? `rgba(255,248,214,${g.bright * 0.74})`
          : `rgba(255,204,92,${g.bright * sheen * 0.60})`;
        ctx.fillRect(-g.w * 0.5 * Math.abs(Math.cos(spin)), -g.h * 0.5, Math.max(1.2, g.w * Math.abs(Math.cos(spin))), g.h);
        ctx.restore();
      }
      ctx.restore();

      // 6. Electric Diagonal Katana-Light Cleave (0.57..0.72) + Chromatic Cut Rings & Ember Sparks
      if (slashProg > 0.005 && slashProg < 0.99) {
        const cleaveFade = Math.sin(slashProg * Math.PI);
        const reach = easeOut(Math.min(1, slashProg * 2.1));
        const dx = width * 0.52 * reach;
        const dy = height * 0.38 * reach;
        const x1 = cx - dx, y1 = brandY + dy;
        const x2 = cx + dx, y2 = brandY - dy;

        ctx.save();
        ctx.globalCompositeOperation = 'lighter';

        ctx.strokeStyle = `rgba(56,240,255,${0.76 * cleaveFade})`;
        ctx.lineWidth = minDim * 0.026 * cleaveFade;
        ctx.beginPath();
        ctx.moveTo(x1 - 3, y1 - 3);
        ctx.lineTo(x2 - 3, y2 - 3);
        ctx.stroke();

        ctx.strokeStyle = `rgba(255,44,88,${0.68 * cleaveFade})`;
        ctx.lineWidth = minDim * 0.024 * cleaveFade;
        ctx.beginPath();
        ctx.moveTo(x1 + 4, y1 + 4);
        ctx.lineTo(x2 + 4, y2 + 4);
        ctx.stroke();

        ctx.strokeStyle = `rgba(255,255,255,${0.98 * cleaveFade})`;
        ctx.lineWidth = minDim * 0.008 * cleaveFade;
        ctx.beginPath();
        ctx.moveTo(x1, y1);
        ctx.lineTo(x2, y2);
        ctx.stroke();

        // Expanding slash shockwave circle around cut center
        const shockR = minDim * (0.06 + easeOut(slashProg) * 0.44);
        ctx.strokeStyle = `rgba(255,224,132,${0.76 * (1 - slashProg)})`;
        ctx.lineWidth = 3.2 * (1 - slashProg);
        ctx.beginPath();
        ctx.arc(cx, brandY, shockR, 0, Math.PI * 2);
        ctx.stroke();

        // Orthogonal blade sparks
        for (let k = 0; k < 12; k++) {
          const frac = (k / 11) * 2 - 1;
          const sx = cx + dx * frac * 0.72;
          const sy = brandY - dy * frac * 0.72;
          const dir = k % 2 === 0 ? -1 : 1;
          const ex = sx + dir * minDim * (0.04 + slashProg * 0.11);
          const ey = sy + dir * minDim * (0.06 + slashProg * 0.14);
          ctx.strokeStyle = k % 3 === 0 ? `rgba(56,240,255,${0.8 * cleaveFade})` : `rgba(255,220,120,${0.8 * cleaveFade})`;
          ctx.lineWidth = 1.6;
          ctx.beginPath();
          ctx.moveTo(sx, sy);
          ctx.lineTo(ex, ey);
          ctx.stroke();
        }
        ctx.restore();
      }

      // 7. Gilded Octagonal Hanko Seal Framing Orbit Mark
      if (settleGlow > 0.01) {
        ctx.save();
        ctx.translate(cx, brandY);
        const r = minDim * 0.165;
        ctx.rotate(p * 0.25);

        ctx.beginPath();
        for (let i = 0; i < 8; i++) {
          const a = (i / 8) * Math.PI * 2 + Math.PI / 8;
          const px = Math.cos(a) * r;
          const py = Math.sin(a) * r;
          if (i === 0) ctx.moveTo(px, py);
          else ctx.lineTo(px, py);
        }
        ctx.closePath();
        ctx.strokeStyle = `rgba(255,214,112,${0.58 * settleGlow})`;
        ctx.lineWidth = 1.9;
        ctx.stroke();

        ctx.rotate(-p * 0.5);
        ctx.strokeStyle = `rgba(56,238,255,${0.42 * settleGlow})`;
        ctx.lineWidth = 1.5;
        for (let c = 0; c < 4; c++) {
          const ba = c * Math.PI * 0.5;
          ctx.beginPath();
          ctx.arc(0, 0, r * 1.16, ba - 0.16, ba + 0.16);
          ctx.stroke();
        }
        ctx.restore();
      }
    }

    function resize() {
      const nextW = Math.max(1, root.clientWidth);
      const nextH = Math.max(1, root.clientHeight);
      const nextS = Math.min(devicePixelRatio || 1, 1.5, Math.sqrt(2200000 / (nextW * nextH)));
      const cw = Math.ceil(nextW * nextS);
      const ch = Math.ceil(nextH * nextS);
      if (nextW === width && nextH === height && nextS === scale && canvas.width === cw && canvas.height === ch) {
        return;
      }
      width = nextW;
      height = nextH;
      scale = nextS;
      canvas.width = cw;
      canvas.height = ch;
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      draw(lastP);
    }

    resize();
    const observer = new ResizeObserver(() => {
      if (!stopped) resize();
    });
    observer.observe(root);

    if (!reduced) {
      const tick = () => {
        if (stopped) return;
        const p = Math.min(1, (performance.now() - started) / duration);
        draw(p);
        if (p < 1) frame = requestAnimationFrame(tick);
      };
      frame = requestAnimationFrame(tick);
    }

    function stop() {
      stopped = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
    }
    function release() {
      stop();
      stage.remove();
    }
    return {
      stop,
      renderFrame(p) {
        if (stopped) return;
        draw(clamp(p));
      },
      release,
    };
  }

  window.OrbitStartupOverdrive = { play };
})();
