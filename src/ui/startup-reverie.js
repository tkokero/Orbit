/* Expressive finite Reverie choreography: moonlit twilight rain on mirror water, sky lanterns, golden dawn. Zero external assets. */
(() => {
  function play(root, { reduced = false, duration = 6800 } = {}) {
    const stage = document.createElement('div');
    stage.className = 'startup-reverie';
    stage.setAttribute('aria-hidden', 'true');
    const canvas = document.createElement('canvas');
    const brand = document.createElement('div');
    brand.className = 'reverie-brand';
    brand.innerHTML =
      '<span class="reverie-mark">' +
      OrbitStartup.logoSvg('reverie-logo') +
      '</span><div class="reverie-wordmark">Orbit</div>';
    stage.append(canvas, brand);
    root.prepend(stage);

    const ctx = canvas.getContext('2d', { alpha: false });
    if (!ctx) {
      return { stop() { stage.remove(); }, release() { stage.remove(); } };
    }

    let width = 1;
    let height = 1;
    let scale = 1;
    let frame = 0;
    let stopped = false;
    let lastP = reduced ? 0.84 : 0;
    const started = performance.now();

    const clamp = (n) => Math.max(0, Math.min(1, n));
    const smooth = (n) => {
      const t = clamp(n);
      return t * t * (3 - 2 * t);
    };
    const easeOut = (n) => 1 - (1 - clamp(n)) ** 3;
    const mix = (a, b, t) => a + (b - a) * clamp(t);
    const mixRgb = (c1, c2, t) => {
      const k = clamp(t);
      return [
        Math.round(mix(c1[0], c2[0], k)),
        Math.round(mix(c1[1], c2[1], k)),
        Math.round(mix(c1[2], c2[2], k)),
      ];
    };
    const rgbStr = (c, a = 1) => (a >= 0.999 ? `rgb(${c[0]},${c[1]},${c[2]})` : `rgba(${c[0]},${c[1]},${c[2]},${a})`);

    let seed = 91837;
    const rand = () => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 4294967296;
    };

    const light = getComputedStyle(root).colorScheme === 'light';

    // Delicate twilight stars (subtle & crisp, fading gracefully as dawn unfolds)
    const stars = Array.from({ length: 78 }, () => ({
      x: rand(),
      y: 0.02 + rand() * 0.48,
      r: 0.45 + rand() * 1.15,
      phase: rand() * Math.PI * 2,
      bright: 0.45 + rand() * 0.55,
    }));

    // Soft sculpted cloud banks illuminated first by moonlight, then rose-amber dawn
    const clouds = [
      { x: 0.22, y: 0.22, rx: 0.28, ry: 0.055, drift: 0.015 },
      { x: 0.72, y: 0.18, rx: 0.30, ry: 0.06, drift: -0.012 },
      { x: 0.48, y: 0.31, rx: 0.38, ry: 0.072, drift: 0.01 },
      { x: 0.16, y: 0.40, rx: 0.24, ry: 0.05, drift: 0.018 },
      { x: 0.84, y: 0.38, rx: 0.25, ry: 0.052, drift: -0.016 },
    ];

    // Fine rain needles hitting the lake and producing multi-ring splashes
    const raindrops = Array.from({ length: 58 }, (_, i) => ({
      x: rand() * 1.15 - 0.05,
      phase: (i / 58 + rand() * 0.12) % 1,
      speed: 2.1 + rand() * 1.1,
      len: 22 + rand() * 34,
      depth: 0.32 + rand() * 0.68,
      targetY: 0.65 + rand() * 0.33,
    }));

    // Dedicated ripple bursts on the mirror lake surface
    const ripples = Array.from({ length: 18 }, (_, i) => ({
      x: 0.08 + rand() * 0.84,
      y: 0.665 + rand() * 0.29,
      start: 0.01 + (i / 18) * 0.42,
      life: 0.15 + rand() * 0.08,
      maxR: 22 + rand() * 40,
      tint: i % 3,
    }));

    // 32 depth-sorted ascending sky lanterns; center gap in later wave leaves a clean window for Orbit
    const lanterns = Array.from({ length: 32 }, (_, i) => {
      const layer = i < 15 ? 0 : i < 27 ? 1 : 2;
      const size = layer === 0 ? 6 + rand() * 4.5 : layer === 1 ? 12 + rand() * 6.5 : 21 + rand() * 9;
      let lx = layer === 2 ? 0.14 + ((i - 27) / 4) * 0.72 + (rand() - 0.5) * 0.05 : 0.05 + rand() * 0.90;
      if (i > 18 && Math.abs(lx - 0.5) < 0.14) {
        lx += lx < 0.5 ? -0.15 : 0.15;
      }
      return {
        x: lx,
        startY: 0.67 + rand() * 0.045,
        riseSpeed: layer === 0 ? 0.16 + rand() * 0.09 : layer === 1 ? 0.27 + rand() * 0.12 : 0.35 + rand() * 0.09,
        delay: 0.10 + (i / 32) * 0.36 + rand() * 0.05,
        swayAmp: (0.01 + rand() * 0.015) * (layer + 1) * 0.45,
        swayFreq: 2.0 + rand() * 1.8,
        swayPhase: rand() * Math.PI * 2,
        flickerPhase: rand() * Math.PI * 2,
        size,
        layer,
        hue: rand(),
      };
    }).sort((a, b) => a.layer - b.layer);

    // Offscreen moon buffer so crescent shadow stays 100% transparent over sky, stars & clouds
    const moonBuf = document.createElement('canvas');
    moonBuf.width = 128;
    moonBuf.height = 128;
    const mCtx = moonBuf.getContext('2d');
    if (mCtx) {
      mCtx.fillStyle = '#f4f8ff';
      mCtx.beginPath();
      mCtx.arc(64, 64, 42, 0, Math.PI * 2);
      mCtx.fill();
      mCtx.globalCompositeOperation = 'destination-out';
      mCtx.beginPath();
      mCtx.arc(81, 56, 38, 0, Math.PI * 2);
      mCtx.fill();
    }

    // Warm fireflies, bokeh sparks, and soft petals rising into foreground depth
    const motes = Array.from({ length: 36 }, (_, i) => ({
      x: rand(),
      y: 0.18 + rand() * 0.74,
      driftX: (rand() > 0.3 ? 1 : -1) * (0.025 + rand() * 0.065),
      driftY: -(0.04 + rand() * 0.09),
      spin: rand() * Math.PI * 2,
      spinRate: (rand() > 0.5 ? 1 : -1) * (2.2 + rand() * 2.8),
      size: 2.2 + rand() * 3.8,
      phase: rand() * Math.PI * 2,
      kind: i % 3, // 0: firefly, 1: golden bokeh/ember, 2: soft petal
    }));

    function draw(p) {
      lastP = p;
      const dawn = smooth((p - 0.16) / 0.56);
      const finale = smooth((p - 0.60) / 0.24);
      const horizonY = height * 0.655;
      const brandY = height * 0.415;

      // 1. Deep sapphire twilight sky dissolving into plum, rose-coral, and liquid amber
      const skyGrad = ctx.createLinearGradient(0, 0, 0, horizonY);
      const cTop = mixRgb(light ? [28, 42, 82] : [9, 14, 38], [24, 20, 56], dawn);
      const cUpper = mixRgb(light ? [46, 62, 108] : [20, 26, 62], [74, 42, 88], dawn);
      const cMid = mixRgb(light ? [72, 84, 128] : [36, 40, 82], [154, 72, 104], dawn);
      const cHor = mixRgb(light ? [116, 114, 152] : [68, 62, 106], [250, 172, 118], dawn);
      skyGrad.addColorStop(0, rgbStr(cTop));
      skyGrad.addColorStop(0.32, rgbStr(cUpper));
      skyGrad.addColorStop(0.68, rgbStr(cMid));
      skyGrad.addColorStop(1, rgbStr(cHor));
      ctx.fillStyle = skyGrad;
      ctx.fillRect(0, 0, width, horizonY + 2);

      // 2. Twinkling dusk stars
      const starVis = (1 - dawn * 0.80) * (0.45 + 0.55 * smooth(p / 0.10));
      if (starVis > 0.02) {
        for (const s of stars) {
          const tw = 0.35 + 0.65 * Math.sin(p * 11 + s.phase);
          ctx.globalAlpha = starVis * s.bright * tw;
          ctx.fillStyle = '#eef4ff';
          ctx.beginPath();
          ctx.arc(s.x * width, s.y * height, s.r, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.globalAlpha = 1;
      }

      // 3. True transparent-backed Crescent Moon (atmospheric silver-blue in Act I, blushing into dawn)
      const moonVis = 1 - finale * 0.52;
      const moonX = width * 0.21;
      const moonY = height * (0.18 + dawn * 0.025);
      const moonR = Math.min(width, height) * 0.040;
      if (moonVis > 0.02) {
        ctx.save();
        ctx.globalCompositeOperation = 'screen';
        const moonHalo = ctx.createRadialGradient(moonX - moonR * 0.2, moonY, moonR * 0.2, moonX, moonY, moonR * 6.8);
        moonHalo.addColorStop(0, `rgba(220,235,255,${0.34 * moonVis})`);
        moonHalo.addColorStop(0.45, `rgba(148,182,245,${0.12 * moonVis})`);
        moonHalo.addColorStop(1, 'rgba(120,150,235,0)');
        ctx.fillStyle = moonHalo;
        ctx.beginPath();
        ctx.arc(moonX, moonY, moonR * 6.8, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();

        ctx.save();
        ctx.globalAlpha = moonVis * 0.94;
        const drawSize = moonR * 3.05;
        ctx.drawImage(moonBuf, moonX - drawSize * 0.5, moonY - drawSize * 0.5, drawSize, drawSize);
        ctx.restore();
      }

      // 4. Painterly soft radial cloud banks catching moonlight -> rose-amber dawn rims
      ctx.save();
      ctx.globalCompositeOperation = 'screen';
      const cloudRim = mixRgb([128, 152, 212], [255, 182, 134], dawn);
      for (const cl of clouds) {
        const cx = (cl.x + p * cl.drift) * width;
        const cy = cl.y * height;
        const rx = cl.rx * width;
        const ry = cl.ry * height;
        ctx.save();
        ctx.translate(cx, cy);
        ctx.scale(rx, ry);
        const cg = ctx.createRadialGradient(0, 0.25, 0.05, 0, 0, 1);
        cg.addColorStop(0, rgbStr(cloudRim, 0.14 + dawn * 0.15));
        cg.addColorStop(0.55, rgbStr(cloudRim, 0.06 + dawn * 0.07));
        cg.addColorStop(1, rgbStr(cloudRim, 0));
        ctx.fillStyle = cg;
        ctx.beginPath();
        ctx.arc(0, 0, 1, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }
      ctx.restore();

      // 5. Rising horizon sun/dawn bloom behind mountain pass
      if (dawn > 0.01) {
        ctx.save();
        ctx.globalCompositeOperation = 'screen';
        const sunR = Math.min(width, height) * (0.38 + dawn * 0.36 + finale * 0.18);
        const sunGrad = ctx.createRadialGradient(width * 0.5, horizonY, 4, width * 0.5, horizonY, sunR);
        sunGrad.addColorStop(0, `rgba(255,240,192,${0.56 * dawn})`);
        sunGrad.addColorStop(0.38, `rgba(252,158,118,${0.30 * dawn})`);
        sunGrad.addColorStop(1, 'rgba(245,146,112,0)');
        ctx.fillStyle = sunGrad;
        ctx.fillRect(0, 0, width, horizonY + 2);
        ctx.restore();
      }

      // 6. Craggy misty alpine mountains with valley valley-fog layers between ridges
      function drawRidge(baseH, amp, freq, phase, color, mirror = false) {
        ctx.fillStyle = color;
        ctx.beginPath();
        ctx.moveTo(0, horizonY);
        const steps = 64;
        for (let i = 0; i <= steps; i++) {
          const t = i / steps;
          const x = t * width;
          const ridge =
            Math.sin(t * freq + phase) * 0.50 +
            Math.sin(t * freq * 2.17 + phase * 1.6) * 0.30 +
            Math.sin(t * freq * 4.9 + phase * 0.7) * 0.14 +
            Math.abs(Math.cos(t * freq * 3.1 + phase)) * 0.16;
          const valley = 1 - Math.exp(-((t - 0.5) ** 2) / 0.085) * 0.56;
          const elev = Math.max(4, (baseH + ridge * amp) * valley);
          ctx.lineTo(x, mirror ? horizonY + elev * 0.56 : horizonY - elev);
        }
        ctx.lineTo(width, horizonY + (mirror ? 0 : 1));
        ctx.closePath();
        ctx.fill();
      }

      const m1 = mixRgb([24, 30, 64], [76, 48, 86], dawn);
      const m2 = mixRgb([16, 22, 48], [46, 30, 62], dawn);
      const m3 = mixRgb([10, 14, 32], [24, 17, 40], dawn);
      drawRidge(height * 0.14, height * 0.055, 6.8, 0.4, rgbStr(m1));

      // Drifting luminous valley mist veil separating mountain depth planes
      const mistGrad = ctx.createLinearGradient(0, horizonY - height * 0.11, 0, horizonY + 4);
      const mistCol = mixRgb([118, 146, 206], [255, 198, 152], dawn);
      mistGrad.addColorStop(0, rgbStr(mistCol, 0));
      mistGrad.addColorStop(0.55, rgbStr(mistCol, 0.16 + dawn * 0.16));
      mistGrad.addColorStop(1, rgbStr(mistCol, 0.04));
      ctx.fillStyle = mistGrad;
      ctx.fillRect(0, horizonY - height * 0.11, width, height * 0.11);

      drawRidge(height * 0.09, height * 0.042, 9.2, 2.2, rgbStr(m2));
      drawRidge(height * 0.048, height * 0.025, 12.8, 4.1, rgbStr(m3));

      // 7. Mirror lake base gradient & upside-down mountain reflections
      const waterGrad = ctx.createLinearGradient(0, horizonY, 0, height);
      waterGrad.addColorStop(0, rgbStr(mixRgb(cHor, [224, 136, 108], dawn * 0.85)));
      waterGrad.addColorStop(0.30, rgbStr(mixRgb(cMid, [76, 44, 78], dawn)));
      waterGrad.addColorStop(0.75, rgbStr(mixRgb([14, 19, 44], [26, 20, 48], dawn)));
      waterGrad.addColorStop(1, rgbStr(mixRgb([7, 10, 24], [12, 12, 30], dawn)));
      ctx.fillStyle = waterGrad;
      ctx.fillRect(0, horizonY, width, height - horizonY);

      ctx.save();
      ctx.globalAlpha = 0.28;
      drawRidge(height * 0.13, height * 0.05, 6.8, 0.4, rgbStr(m1), true);
      ctx.globalAlpha = 0.22;
      drawRidge(height * 0.085, height * 0.036, 9.2, 2.2, rgbStr(m2), true);
      ctx.restore();

      // Soft liquid moonlight column on the left side of the lake during Act I
      if (moonVis > 0.05) {
        ctx.save();
        ctx.globalCompositeOperation = 'screen';
        for (let r = 0; r < 14; r++) {
          const rt = r / 13;
          const wy = horizonY + 8 + rt * (height - horizonY) * 0.68;
          const ww = (18 + rt * 52) * (0.65 + 0.35 * Math.sin(p * 16 + r * 1.4));
          const sx = moonX + Math.sin(p * 9 + r * 2.1) * (4 + rt * 9);
          const alpha = 0.16 * moonVis * (1 - dawn * 0.68) * (1 - rt * 0.55);
          const mg = ctx.createLinearGradient(sx - ww * 0.5, wy, sx + ww * 0.5, wy);
          mg.addColorStop(0, 'rgba(205,226,255,0)');
          mg.addColorStop(0.5, `rgba(216,234,255,${alpha})`);
          mg.addColorStop(1, 'rgba(205,226,255,0)');
          ctx.fillStyle = mg;
          ctx.fillRect(sx - ww * 0.5, wy, ww, 2.2);
        }
        ctx.restore();
      }

      //Painterly golden sunrise path shimmering softly across center lake in Act II-III
      if (dawn > 0.02) {
        ctx.save();
        ctx.globalCompositeOperation = 'screen';
        for (let r = 0; r < 20; r++) {
          const rt = r / 19;
          const wy = horizonY + 4 + rt * (height - horizonY) * 0.80;
          const ww = Math.min(width * 0.42, 40 + rt * 210) * (0.68 + 0.32 * Math.sin(p * 15 + r * 1.3));
          const sx = width * 0.5 + Math.sin(p * 11 + r * 1.9) * (6 + rt * 14);
          const alpha = 0.24 * dawn * (1 - rt * 0.52);
          const sg = ctx.createLinearGradient(sx - ww * 0.5, wy, sx + ww * 0.5, wy);
          sg.addColorStop(0, 'rgba(255,176,112,0)');
          sg.addColorStop(0.5, `rgba(255,220,156,${alpha})`);
          sg.addColorStop(1, 'rgba(255,176,112,0)');
          ctx.fillStyle = sg;
          ctx.fillRect(sx - ww * 0.5, wy, ww, 2.6);
        }
        ctx.restore();
      }

      // 8. Act I: Fine glistening rain needles & concentric multi-ring ripples
      const rainVis = (0.35 + 0.65 * smooth(p / 0.06)) * (1 - smooth((p - 0.32) / 0.16));
      if (rainVis > 0.01) {
        ctx.save();
        ctx.lineWidth = 0.85;
        for (const drop of raindrops) {
          const cycle = (drop.phase + p * drop.speed) % 1;
          const dy = cycle * drop.targetY * height;
          const dx = drop.x * width - dy * 0.12;
          const tailY = dy - drop.len;
          const tailX = dx + drop.len * 0.12;
          const alpha = rainVis * drop.depth * 0.45 * (1 - clamp((cycle - 0.85) / 0.15));
          const rg = ctx.createLinearGradient(tailX, tailY, dx, dy);
          rg.addColorStop(0, 'rgba(196,220,255,0)');
          rg.addColorStop(1, `rgba(218,236,255,${alpha})`);
          ctx.strokeStyle = rg;
          ctx.beginPath();
          ctx.moveTo(tailX, tailY);
          ctx.lineTo(dx, dy);
          ctx.stroke();
        }
        ctx.restore();
      }

      for (const rip of ripples) {
        const rp = (p - rip.start) / rip.life;
        if (rp <= 0 || rp >= 1) continue;
        const alpha = (1 - rp) * 0.68 * (1 - finale * 0.55);
        const rx = easeOut(rp) * rip.maxR;
        const ry = rx * 0.22;
        const cx = rip.x * width;
        const cy = rip.y * height;
        const colBase =
          rip.tint === 0
            ? '196,226,255'
            : rip.tint === 1
              ? '255,208,158'
              : '234,196,255';

        ctx.save();
        ctx.strokeStyle = `rgba(${colBase},${alpha})`;
        ctx.lineWidth = Math.max(0.75, 1.65 * (1 - rp));
        ctx.beginPath();
        ctx.ellipse(cx, cy, Math.max(1, rx), Math.max(0.5, ry), 0, 0, Math.PI * 2);
        ctx.stroke();

        // Inner harmonic secondary ripple ring
        if (rp > 0.16 && rx > 8) {
          const rx2 = easeOut(rp - 0.16) * rip.maxR * 0.66;
          ctx.strokeStyle = `rgba(${colBase},${alpha * 0.65})`;
          ctx.lineWidth = 0.85;
          ctx.beginPath();
          ctx.ellipse(cx, cy, Math.max(1, rx2), Math.max(0.4, rx2 * 0.22), 0, 0, Math.PI * 2);
          ctx.stroke();
        }

        // Tiny bright impact crown during initial splash frame
        if (rp < 0.22) {
          const pop = Math.sin((rp / 0.22) * Math.PI);
          ctx.fillStyle = `rgba(236,246,255,${0.75 * pop})`;
          ctx.beginPath();
          ctx.arc(cx, cy - pop * 4.5, 1.25, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.restore();
      }

      // 9. Act II: Ascending paper lanterns & live sinusoidal lake reflections
      for (const l of lanterns) {
        const lp = clamp((p - l.delay) / (1 - l.delay));
        if (lp <= 0) continue;
        const lift = easeOut(lp * 0.94) * l.riseSpeed * height * 1.15;
        const sway = Math.sin(p * l.swayFreq + l.swayPhase) * l.swayAmp * width;
        const lx = l.x * width + sway;
        const ly = l.startY * height - lift;
        const distBrand = Math.hypot(lx - width * 0.5, ly - brandY);
        const brandVeil = 1 - finale * 0.88 * Math.exp(-(distBrand * distBrand) / 9200);
        const alpha = smooth(lp / 0.12) * (1 - smooth((p - 0.88) / 0.12) * 0.35) * brandVeil;
        const flicker = 0.88 + 0.12 * Math.sin(p * 28 + l.flickerPhase);

        // Reflection in the mirror lake
        if (alpha > 0.01 && ly < horizonY) {
          const dist = horizonY - ly;
          const refCenterY = horizonY + dist * 0.68;
          if (refCenterY <= height + 28) {
            const spread = Math.min(185, l.size * 3.1 + dist * 0.10);
            const colHeight = Math.max(12, l.size * 3.8);
            const slices = l.size > 17 ? 10 : 6;
            ctx.save();
            ctx.globalCompositeOperation = 'screen';
            for (let s = 0; s < slices; s++) {
              const st = s / (slices - 1);
              const sy = refCenterY + (st - 0.5) * colHeight;
              if (sy <= horizonY + 1 || sy >= height) continue;
              const waveShift = Math.sin(p * 18 + sy * 0.15 + lx * 0.02) * (2.5 + st * 4.5);
              const sliceW = spread * (0.45 + 0.55 * Math.sin(st * Math.PI));
              const sliceAlpha =
                alpha *
                (0.15 + 0.12 * flicker) *
                Math.sin(st * Math.PI) *
                (1 - clamp((refCenterY - horizonY) / (height * 0.42)) * 0.45);
              if (sliceAlpha <= 0.005) continue;
              const grad = ctx.createLinearGradient(lx + waveShift - sliceW, sy, lx + waveShift + sliceW, sy);
              grad.addColorStop(0, 'rgba(255,148,96,0)');
              grad.addColorStop(0.5, `rgba(255,214,140,${sliceAlpha})`);
              grad.addColorStop(1, 'rgba(255,148,96,0)');
              ctx.fillStyle = grad;
              ctx.fillRect(lx + waveShift - sliceW, sy, sliceW * 2, 2.2);
            }
            ctx.restore();
          }
        }

        // Lantern glow & body
        if (alpha > 0.01 && l.size > 1) {
          const w = l.size * 0.76;
          const h = l.size * 1.12;
          const glowR = l.size * 3.9;

          ctx.save();
          ctx.globalCompositeOperation = 'screen';
          const halo = ctx.createRadialGradient(lx, ly + h * 0.12, l.size * 0.12, lx, ly + h * 0.12, glowR);
          halo.addColorStop(0, `rgba(255,224,154,${0.36 * alpha * flicker})`);
          halo.addColorStop(
            0.44,
            l.hue > 0.5 ? `rgba(255,142,108,${0.15 * alpha})` : `rgba(255,172,110,${0.15 * alpha})`
          );
          halo.addColorStop(1, 'rgba(255,130,90,0)');
          ctx.fillStyle = halo;
          ctx.beginPath();
          ctx.arc(lx, ly + h * 0.12, glowR, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();

          ctx.save();
          ctx.globalAlpha = alpha;
          const bodyGrad = ctx.createLinearGradient(lx, ly - h, lx, ly + h);
          bodyGrad.addColorStop(0, l.hue > 0.5 ? '#d65d53' : '#df784c');
          bodyGrad.addColorStop(0.52, '#ffba6c');
          bodyGrad.addColorStop(1, '#fff5cc');
          ctx.fillStyle = bodyGrad;
          ctx.beginPath();
          ctx.moveTo(lx - w * 0.46, ly - h);
          ctx.bezierCurveTo(lx - w * 1.16, ly - h * 0.45, lx - w * 1.04, ly + h * 0.56, lx - w * 0.60, ly + h * 0.92);
          ctx.lineTo(lx + w * 0.60, ly + h * 0.92);
          ctx.bezierCurveTo(lx + w * 1.04, ly + h * 0.56, lx + w * 1.16, ly - h * 0.45, lx + w * 0.46, ly - h);
          ctx.closePath();
          ctx.fill();

          // Delicate horizontal paper ribs on medium/hero lanterns
          if (l.size > 11) {
            ctx.strokeStyle = 'rgba(130,52,32,0.22)';
            ctx.lineWidth = 0.7;
            ctx.beginPath();
            ctx.moveTo(lx - w * 0.88, ly - h * 0.15);
            ctx.quadraticCurveTo(lx, ly - h * 0.08, lx + w * 0.88, ly - h * 0.15);
            ctx.moveTo(lx - w * 0.78, ly + h * 0.35);
            ctx.quadraticCurveTo(lx, ly + h * 0.42, lx + w * 0.78, ly + h * 0.35);
            ctx.stroke();
          }

          // Bottom ring & bright candle core
          ctx.strokeStyle = 'rgba(72,30,26,0.55)';
          ctx.lineWidth = Math.max(0.7, l.size * 0.075);
          ctx.beginPath();
          ctx.ellipse(lx, ly + h * 0.92, w * 0.60, Math.max(1, h * 0.12), 0, 0, Math.PI * 2);
          ctx.stroke();

          ctx.fillStyle = '#fffef4';
          ctx.beginPath();
          ctx.ellipse(lx, ly + h * 0.56, w * 0.25 * flicker, h * 0.24 * flicker, 0, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        }
      }

      // 10. Floating fireflies, golden embers & sunlit blossom petals
      const moteVis = smooth((p - 0.16) / 0.18);
      if (moteVis > 0.01) {
        ctx.save();
        for (const m of motes) {
          const mx = ((m.x + p * m.driftX + Math.sin(p * 5 + m.phase) * 0.025 + 1) % 1) * width;
          const my = ((m.y + p * m.driftY + 1) % 1) * height;
          const pulse = 0.45 + 0.55 * Math.sin(p * 13 + m.phase);
          if (m.kind === 0) {
            ctx.globalAlpha = moteVis * pulse * 0.88;
            ctx.fillStyle = '#ffeb9e';
            ctx.beginPath();
            ctx.arc(mx, my, m.size * 0.42, 0, Math.PI * 2);
            ctx.fill();
          } else if (m.kind === 1) {
            ctx.globalAlpha = moteVis * pulse * 0.24;
            const bg = ctx.createRadialGradient(mx, my, 0, mx, my, m.size * 2.8);
            bg.addColorStop(0, 'rgba(255,218,148,1)');
            bg.addColorStop(1, 'rgba(255,175,112,0)');
            ctx.fillStyle = bg;
            ctx.beginPath();
            ctx.arc(mx, my, m.size * 2.8, 0, Math.PI * 2);
            ctx.fill();
          } else {
            ctx.save();
            ctx.translate(mx, my);
            ctx.rotate(m.spin + p * m.spinRate);
            ctx.scale(1, 0.55 + 0.4 * Math.sin(p * 8 + m.phase));
            ctx.globalAlpha = moteVis * pulse * 0.72;
            ctx.fillStyle = '#ffd9e2';
            ctx.beginPath();
            ctx.ellipse(0, 0, m.size, m.size * 0.5, 0, 0, Math.PI * 2);
            ctx.fill();
            ctx.restore();
          }
        }
        ctx.restore();
      }

      // 11. Act III: Golden sunbeams & Orbit's dual-strand light ribbon crowning the reveal
      const arcStart = smooth((p - 0.50) / 0.25);
      const arcFade = 1 - smooth((p - 0.84) / 0.16) * 0.72;
      if (arcStart > 0.01 && arcFade > 0.01) {
        ctx.save();
        ctx.globalCompositeOperation = 'screen';
        const cx = width * 0.5;
        const cy = brandY;
        const rx = Math.min(width, height) * 0.28;
        const ry = rx * 0.30;
        const tilt = -0.488;
        ctx.translate(cx, cy);
        ctx.rotate(tilt);

        // Soft volumetric dawn light fans behind the Orbit crest (velvety wedges instead of hard spokes)
        const rayAlpha = smooth((p - 0.56) / 0.18) * (1 - smooth((p - 0.88) / 0.12) * 0.42);
        if (rayAlpha > 0.01) {
          ctx.save();
          ctx.rotate(-tilt);
          const haloCenter = ctx.createRadialGradient(0, 0, 8, 0, 0, Math.min(width, height) * 0.32);
          haloCenter.addColorStop(0, `rgba(255,232,178,${0.32 * rayAlpha})`);
          haloCenter.addColorStop(0.5, `rgba(255,168,128,${0.14 * rayAlpha})`);
          haloCenter.addColorStop(1, 'rgba(255,150,118,0)');
          ctx.fillStyle = haloCenter;
          ctx.beginPath();
          ctx.arc(0, 0, Math.min(width, height) * 0.32, 0, Math.PI * 2);
          ctx.fill();

          for (let i = 0; i < 10; i++) {
            const ra = (i / 10) * Math.PI * 2 + p * 0.18;
            const spread = 0.08 + (i % 2) * 0.04;
            const rLen = Math.min(width, height) * (0.28 + 0.16 * (i % 2 ? 0.72 : 1)) * easeOut((p - 0.56) / 0.26);
            const gx = Math.cos(ra) * rLen;
            const gy = Math.sin(ra) * rLen;
            const rg = ctx.createLinearGradient(0, 0, gx, gy);
            rg.addColorStop(0, `rgba(255,236,184,${0.18 * rayAlpha})`);
            rg.addColorStop(1, 'rgba(255,172,125,0)');
            ctx.fillStyle = rg;
            ctx.beginPath();
            ctx.moveTo(0, 0);
            ctx.lineTo(Math.cos(ra - spread) * rLen, Math.sin(ra - spread) * rLen);
            ctx.lineTo(Math.cos(ra + spread) * rLen, Math.sin(ra + spread) * rLen);
            ctx.closePath();
            ctx.fill();
          }
          ctx.restore();
        }

        const sweepEnd = -Math.PI * 0.92 + Math.PI * 2.18 * arcStart;
        const sweepBegin = Math.max(-Math.PI * 0.92, sweepEnd - Math.PI * 1.25);

        // Warm gold main ribbon
        ctx.strokeStyle = `rgba(255,212,146,${0.78 * arcFade})`;
        ctx.lineWidth = 2.6;
        ctx.beginPath();
        ctx.ellipse(0, 0, rx, ry, 0, sweepBegin, sweepEnd);
        ctx.stroke();

        // Companion aquamarine shimmer echo
        ctx.strokeStyle = `rgba(126,245,213,${0.46 * arcFade})`;
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        ctx.ellipse(0, 0, rx * 1.07, ry * 1.08, 0, sweepBegin + 0.15, sweepEnd - 0.06);
        ctx.stroke();

        const hx = Math.cos(sweepEnd) * rx;
        const hy = Math.sin(sweepEnd) * ry;
        const headGlow = ctx.createRadialGradient(hx, hy, 1, hx, hy, 20);
        headGlow.addColorStop(0, `rgba(255,252,230,${0.95 * arcFade})`);
        headGlow.addColorStop(1, 'rgba(255,180,120,0)');
        ctx.fillStyle = headGlow;
        ctx.beginPath();
        ctx.arc(hx, hy, 20, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }

      // 12. Foreground framing silhouettes: overhanging willow wisps & lakeside reeds
      const sway = Math.sin(p * 7.2) * 8 + Math.cos(p * 4.1) * 4.5;
      const reedCol = rgbStr(mixRgb([8, 12, 28], [22, 16, 32], dawn));
      ctx.save();
      ctx.strokeStyle = reedCol;
      ctx.fillStyle = reedCol;
      const stalks = [
        [0.025, 0.25, 1.15],
        [0.055, 0.32, 0.95],
        [0.082, 0.21, 1.35],
        [0.115, 0.15, 0.85],
        [0.145, 0.11, 1.1],
        [0.86, 0.12, -1.0],
        [0.895, 0.18, -0.9],
        [0.925, 0.27, -1.2],
        [0.96, 0.31, -0.85],
        [0.985, 0.22, -1.1],
      ];
      for (const [rx, rh, lean] of stalks) {
        const bx = rx * width;
        const by = height + 6;
        const tx = bx + lean * 22 + sway * (0.65 + rh);
        const ty = height - rh * height;
        ctx.lineWidth = Math.max(1.6, width * 0.0020);
        ctx.beginPath();
        ctx.moveTo(bx, by);
        ctx.quadraticCurveTo(bx + lean * 8 + sway * 0.35, mix(by, ty, 0.55), tx, ty);
        ctx.stroke();

        ctx.beginPath();
        ctx.ellipse(tx, ty, 2.6, 11, Math.atan2(ty - by, tx - bx) + Math.PI * 0.5, 0, Math.PI * 2);
        ctx.fill();
      }

      // Organic tapering willow foliage drapes in upper left and right corners
      const willowCorners = [
        [0, -0.02, 0.12, 0.19, 1],
        [0.03, -0.02, 0.07, 0.24, 1],
        [1, -0.02, 0.88, 0.19, -1],
        [0.97, -0.02, 0.93, 0.24, -1],
      ];
      for (const [sx, sy, ex, ey, dir] of willowCorners) {
        const x0 = sx * width;
        const y0 = sy * height;
        const x1 = ex * width + sway * 0.55;
        const y1 = ey * height;
        const cx = mix(x0, x1, 0.52);
        const cy = mix(y0, y1, 0.28);
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.moveTo(x0, y0);
        ctx.quadraticCurveTo(cx, cy, x1, y1);
        ctx.stroke();
        for (let t = 0.22; t <= 0.96; t += 0.18) {
          const mt = 1 - t;
          const px = mt * mt * x0 + 2 * mt * t * cx + t * t * x1;
          const py = mt * mt * y0 + 2 * mt * t * cy + t * t * y1;
          const dropLen = (24 + t * 34) * (height / 720);
          ctx.lineWidth = 0.9;
          ctx.beginPath();
          ctx.moveTo(px, py);
          ctx.quadraticCurveTo(px + dir * 4 + sway * 0.22, py + dropLen * 0.55, px + dir * 2 + sway * 0.35, py + dropLen);
          ctx.stroke();
          for (let k = 0.35; k <= 0.95; k += 0.3) {
            const lx = px + (dir * 2 + sway * 0.35) * k;
            const ly = py + dropLen * k;
            ctx.beginPath();
            ctx.ellipse(lx, ly, 1.7, 5.4, dir * 0.18, 0, Math.PI * 2);
            ctx.fill();
          }
        }
      }
      ctx.restore();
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

  window.OrbitStartupReverie = { play };
})();
