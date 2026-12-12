/* Expressive finite Tempest choreography: soft volumetric thunderheads over craggy basalt sea cliffs & curling ocean swells, branched lightning illuminating clouds & foam, parting into a platinum-gold storm-eye sunbreak. Zero external assets. */
(() => {
  function play(root, { reduced = false, duration = 6800 } = {}) {
    const stage = document.createElement('div');
    stage.className = 'startup-tempest';
    stage.setAttribute('aria-hidden', 'true');
    const canvas = document.createElement('canvas');
    const brand = document.createElement('div');
    brand.className = 'tempest-brand';
    brand.innerHTML =
      '<span class="tempest-mark">' +
      OrbitStartup.logoSvg('tempest-logo') +
      '</span><div class="tempest-wordmark">Orbit</div>';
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
    let lastP = reduced ? 0.84 : 0;
    const started = performance.now();

    const clamp = (n) => Math.max(0, Math.min(1, n));
    const smooth = (n) => {
      const t = clamp(n);
      return t * t * (3 - 2 * t);
    };
    const mix = (a, b, t) => a + (b - a) * clamp(t);
    const mixRgb = (c1, c2, t) => [
      Math.round(mix(c1[0], c2[0], t)),
      Math.round(mix(c1[1], c2[1], t)),
      Math.round(mix(c1[2], c2[2], t)),
    ];
    const rgbStr = (c, a = 1) =>
      a >= 0.999 ? `rgb(${c[0]},${c[1]},${c[2]})` : `rgba(${c[0]},${c[1]},${c[2]},${a})`;

    let seed = 64013;
    const rand = () => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 4294967296;
    };

    function makeBolt(x0, y0, x1, y1, jitter, branches = 4) {
      let pts = [{ x: x0, y: y0 }, { x: x1, y: y1 }];
      for (let iter = 0; iter < 5; iter++) {
        const next = [pts[0]];
        const j = jitter / (1 << iter);
        for (let i = 0; i < pts.length - 1; i++) {
          const a = pts[i], b = pts[i + 1];
          const mx = (a.x + b.x) * 0.5 + (rand() - 0.5) * j;
          const my = (a.y + b.y) * 0.5 + (rand() - 0.5) * j * 0.35;
          next.push({ x: mx, y: my }, b);
        }
        pts = next;
      }
      const twigs = [];
      for (let b = 0; b < branches; b++) {
        const idx = 5 + Math.floor(rand() * (pts.length - 10));
        const origin = pts[idx];
        const dir = rand() < 0.5 ? -1 : 1;
        const bx1 = origin.x + dir * (0.04 + rand() * 0.11);
        const by1 = origin.y + (0.07 + rand() * 0.15);
        let sub = [origin, { x: bx1, y: by1 }];
        for (let k = 0; k < 3; k++) {
          const n = [sub[0]];
          for (let j = 0; j < sub.length - 1; j++) {
            const sa = sub[j], sb = sub[j + 1];
            n.push({ x: (sa.x + sb.x) * 0.5 + (rand() - 0.5) * 0.035 / (k + 1), y: (sa.y + sb.y) * 0.5 }, sb);
          }
          sub = n;
        }
        twigs.push(sub);
      }
      return { trunk: pts, twigs, originX: x0, originY: y0, hitX: x1 };
    }

    const strikes = [
      { peak: 0.16, tint: [148, 226, 255], bolt: makeBolt(0.28, 0.10, 0.24, 0.65, 0.085, 4) },
      { peak: 0.34, tint: [204, 184, 255], bolt: makeBolt(0.73, 0.08, 0.77, 0.65, 0.09, 5) },
      { peak: 0.48, tint: [255, 242, 206], bolt: makeBolt(0.50, 0.05, 0.52, 0.66, 0.10, 6) },
    ];

    // Dense soft-feathered volumetric cloud billows (54 puffs -> zero hard boundary seams)
    const cloudClusters = Array.from({ length: 54 }, (_, i) => {
      const side = i % 2 === 0 ? -1 : 1;
      const cluster = (i / 54);
      return {
        side,
        x: 0.5 + side * (0.03 + cluster * 0.48 + (rand() - 0.5) * 0.14),
        y: 0.02 + rand() * 0.41,
        rx: 0.12 + rand() * 0.16,
        ry: 0.055 + rand() * 0.075,
        layer: i < 26 ? 0 : 1,
        drift: side * (0.035 + rand() * 0.045),
        hueJitter: rand(),
      };
    });

    const rain = Array.from({ length: 88 }, (_, i) => ({
      x: rand() * 1.3 - 0.15,
      y: rand() * 0.78,
      speed: 2.2 + rand() * 1.4,
      len: 18 + rand() * 28,
      phase: (i / 88 + rand() * 0.1) % 1,
    }));

    const spray = Array.from({ length: 56 }, () => ({
      x: 0.05 + rand() * 0.90,
      y: 0.60 + rand() * 0.20,
      vx: (rand() - 0.5) * 0.06,
      vy: -0.04 - rand() * 0.08,
      r: 0.8 + rand() * 1.8,
      phase: rand() * Math.PI * 2,
    }));

    // Draw a zero-hard-edge feathered volumetric cloud puff by centering radial stops in scaled ellipse space
    function drawSoftCloudPuff(px, py, rx, ry, centerColor, midColor, centerAlpha, midAlpha) {
      if (centerAlpha <= 0.005 || rx <= 2 || ry <= 2) return;
      ctx.save();
      ctx.translate(px, py);
      ctx.scale(rx, ry);
      const grad = ctx.createRadialGradient(0, 0, 0.04, 0, 0, 1);
      grad.addColorStop(0, rgbStr(centerColor, centerAlpha));
      grad.addColorStop(0.5, rgbStr(midColor, midAlpha));
      grad.addColorStop(1, rgbStr(midColor, 0));
      ctx.fillStyle = grad;
      ctx.beginPath();
      ctx.arc(0, 0, 1, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    function drawCraggyCliffs(horizonY, flashLight, eyeGlow) {
      // Distant hazy outer basalt headland spires first
      for (const side of [-1, 1]) {
        ctx.save();
        ctx.beginPath();
        if (side < 0) {
          ctx.moveTo(0, horizonY + 12);
          ctx.lineTo(0, horizonY - height * 0.30);
          ctx.lineTo(width * 0.035, horizonY - height * 0.33);
          ctx.lineTo(width * 0.068, horizonY - height * 0.21);
          ctx.lineTo(width * 0.11, horizonY - height * 0.25);
          ctx.lineTo(width * 0.145, horizonY - height * 0.15);
          ctx.lineTo(width * 0.20, horizonY - height * 0.06);
          ctx.lineTo(width * 0.26, horizonY + 12);
        } else {
          ctx.moveTo(width, horizonY + 12);
          ctx.lineTo(width, horizonY - height * 0.31);
          ctx.lineTo(width * 0.96, horizonY - height * 0.35);
          ctx.lineTo(width * 0.92, horizonY - height * 0.22);
          ctx.lineTo(width * 0.875, horizonY - height * 0.26);
          ctx.lineTo(width * 0.835, horizonY - height * 0.14);
          ctx.lineTo(width * 0.78, horizonY - height * 0.07);
          ctx.lineTo(width * 0.73, horizonY + 12);
        }
        ctx.closePath();
        const farCol = mixRgb([12, 18, 32], [32, 44, 62], eyeGlow * 0.65);
        ctx.fillStyle = rgbStr(farCol, 0.78);
        ctx.fill();

        // Foreground jagged basalt silhouette with sharp rocky facet ridge
        ctx.beginPath();
        if (side < 0) {
          ctx.moveTo(0, horizonY + 14);
          ctx.lineTo(0, horizonY - height * 0.23);
          ctx.lineTo(width * 0.042, horizonY - height * 0.26);
          ctx.lineTo(width * 0.065, horizonY - height * 0.18);
          ctx.lineTo(width * 0.095, horizonY - height * 0.21);
          ctx.lineTo(width * 0.125, horizonY - height * 0.12);
          ctx.lineTo(width * 0.165, horizonY - height * 0.14);
          ctx.lineTo(width * 0.225, horizonY + 14);
        } else {
          ctx.moveTo(width, horizonY + 14);
          ctx.lineTo(width, horizonY - height * 0.25);
          ctx.lineTo(width * 0.955, horizonY - height * 0.28);
          ctx.lineTo(width * 0.925, horizonY - height * 0.19);
          ctx.lineTo(width * 0.895, horizonY - height * 0.22);
          ctx.lineTo(width * 0.86, horizonY - height * 0.13);
          ctx.lineTo(width * 0.82, horizonY - height * 0.15);
          ctx.lineTo(width * 0.765, horizonY + 14);
        }
        ctx.closePath();
        ctx.fillStyle = '#04060d';
        ctx.fill();

        // Rim highlight from lightning / eye sunbreak along rock ridge facing center
        const rimAlpha = clamp(flashLight * 0.85 + eyeGlow * 0.78);
        if (rimAlpha > 0.02) {
          ctx.strokeStyle = rgbStr(mixRgb([146, 218, 255], [255, 212, 134], eyeGlow), rimAlpha * 0.65);
          ctx.lineWidth = 1.5;
          ctx.stroke();
        }
        ctx.restore();
      }
    }

    function drawBolt(strike, intensity, horizonY) {
      if (intensity <= 0.01) return;
      const { bolt, tint } = strike;
      ctx.save();
      ctx.globalCompositeOperation = 'lighter';

      const ox = bolt.originX * width;
      const oy = bolt.originY * height;
      const cloudBloom = ctx.createRadialGradient(ox, oy, 4, ox, oy, Math.min(width, height) * 0.36);
      cloudBloom.addColorStop(0, `rgba(255,255,255,${intensity * 0.72})`);
      cloudBloom.addColorStop(0.35, rgbStr(tint, intensity * 0.42));
      cloudBloom.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = cloudBloom;
      ctx.beginPath();
      ctx.arc(ox, oy, Math.min(width, height) * 0.36, 0, Math.PI * 2);
      ctx.fill();

      const passes = [
        { width: 9.5, style: rgbStr(tint, intensity * 0.25) },
        { width: 4.0, style: rgbStr(tint, intensity * 0.68) },
        { width: 1.5, style: `rgba(255,255,255,${intensity * 0.98})` },
      ];
      for (const pass of passes) {
        ctx.strokeStyle = pass.style;
        ctx.lineWidth = pass.width;
        ctx.beginPath();
        bolt.trunk.forEach((pt, idx) => {
          const px = pt.x * width;
          const py = pt.y * height;
          if (idx === 0) ctx.moveTo(px, py);
          else ctx.lineTo(px, py);
        });
        ctx.stroke();

        ctx.lineWidth = pass.width * 0.55;
        for (const twig of bolt.twigs) {
          ctx.beginPath();
          twig.forEach((pt, idx) => {
            const px = pt.x * width;
            const py = pt.y * height;
            if (idx === 0) ctx.moveTo(px, py);
            else ctx.lineTo(px, py);
          });
          ctx.stroke();
        }
      }

      const hx = bolt.hitX * width;
      const hitGlow = ctx.createRadialGradient(hx, horizonY, 2, hx, horizonY, Math.min(width, height) * 0.16);
      hitGlow.addColorStop(0, `rgba(255,255,255,${intensity * 0.68})`);
      hitGlow.addColorStop(0.45, rgbStr(tint, intensity * 0.30));
      hitGlow.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = hitGlow;
      ctx.beginPath();
      ctx.ellipse(hx, horizonY, Math.min(width, height) * 0.16, Math.min(width, height) * 0.055, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    function draw(rawP) {
      const p = clamp(rawP);
      lastP = p;
      const minDim = Math.min(width, height);
      const cx = width * 0.5;
      const brandY = height <= 420 ? height * 0.44 : height * 0.45;
      const horizonY = height * 0.655;

      const eyeOpen = smooth((p - 0.49) / 0.29);
      const stormCalm = 1 - eyeOpen * 0.72;

      const activeStrikes = strikes.map((s) => {
        const dt = p - s.peak;
        let lum = 0;
        if (Math.abs(dt) < 0.042) {
          lum = (1 - Math.abs(dt) / 0.042) ** 1.6;
          if (dt > 0.008 && dt < 0.024) lum = Math.max(lum, 0.72);
        }
        return { s, lum };
      });
      const flashTotal = clamp(activeStrikes.reduce((acc, item) => acc + item.lum, 0));

      // 1. Churning Storm Sky -> Golden Sunbreak Horizon
      const skyTop = mixRgb([5, 8, 17], [16, 40, 68], eyeOpen * 0.88 + flashTotal * 0.22);
      const skyMid = mixRgb([12, 20, 38], [46, 84, 118], eyeOpen * 0.80 + flashTotal * 0.28);
      const skyHoriz = mixRgb([20, 32, 54], [242, 182, 108], eyeOpen * 0.82 + flashTotal * 0.18);

      const sky = ctx.createLinearGradient(0, 0, 0, horizonY + 8);
      sky.addColorStop(0, rgbStr(skyTop));
      sky.addColorStop(0.55, rgbStr(skyMid));
      sky.addColorStop(1, rgbStr(skyHoriz));
      ctx.fillStyle = sky;
      ctx.fillRect(0, 0, width, horizonY + 8);

      // 2. Seamless Feathered Sunbreak & Crepuscular God Rays pouring from above eye horizon
      if (eyeOpen > 0.02) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        const sunY = brandY * 0.92;

        // Soft upper atmospheric sunbreak glow (zero hard flat top!)
        const upperBloom = ctx.createRadialGradient(cx, height * 0.06, 0, cx, height * 0.18, minDim * 0.56);
        upperBloom.addColorStop(0, `rgba(255,244,208,${0.44 * eyeOpen})`);
        upperBloom.addColorStop(0.5, `rgba(255,204,116,${0.22 * eyeOpen})`);
        upperBloom.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = upperBloom;
        ctx.beginPath();
        ctx.arc(cx, height * 0.18, minDim * 0.56, 0, Math.PI * 2);
        ctx.fill();

        const sunGlow = ctx.createRadialGradient(cx, sunY, minDim * 0.04, cx, sunY, minDim * 0.64);
        sunGlow.addColorStop(0, `rgba(255,246,214,${0.46 * eyeOpen})`);
        sunGlow.addColorStop(0.36, `rgba(255,200,110,${0.28 * eyeOpen})`);
        sunGlow.addColorStop(0.72, `rgba(88,184,228,${0.10 * eyeOpen})`);
        sunGlow.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = sunGlow;
        ctx.beginPath();
        ctx.arc(cx, sunY, minDim * 0.64, 0, Math.PI * 2);
        ctx.fill();

        // Sweeping asymmetric golden crepuscular shafts pouring softly through parted storm banks
        const apexY = -height * 0.28;
        const shafts = [
          { off: -0.34, topW: 0.06, botW: 0.14, a: 0.08 },
          { off: -0.18, topW: 0.08, botW: 0.16, a: 0.11 },
          { off: -0.04, topW: 0.11, botW: 0.22, a: 0.14 },
          { off: 0.10, topW: 0.09, botW: 0.18, a: 0.12 },
          { off: 0.28, topW: 0.07, botW: 0.15, a: 0.085 },
        ];
        for (const sh of shafts) {
          const topX = cx + sh.off * minDim * 0.35;
          const bx = cx + sh.off * width * 0.92;
          const thw = minDim * sh.topW;
          const bhw = minDim * sh.botW;
          const rg = ctx.createLinearGradient(topX, 0, bx, horizonY + 18);
          rg.addColorStop(0, 'rgba(255,244,205,0)');
          rg.addColorStop(0.22, `rgba(255,238,186,${sh.a * eyeOpen})`);
          rg.addColorStop(0.68, `rgba(255,198,112,${sh.a * 0.72 * eyeOpen})`);
          rg.addColorStop(1, 'rgba(255,190,105,0)');
          ctx.fillStyle = rg;
          ctx.beginPath();
          ctx.moveTo(topX - thw, apexY);
          ctx.lineTo(topX + thw, apexY);
          ctx.lineTo(bx + bhw, horizonY + 18);
          ctx.lineTo(bx - bhw, horizonY + 18);
          ctx.closePath();
          ctx.fill();
        }
        ctx.restore();
      }

      // 3. Back Layer Volumetric Anvil Storm Clouds (parting gracefully while framing left/right flanks)
      for (const c of cloudClusters) {
        if (c.layer !== 0) continue;
        const partShift = c.side * eyeOpen * 0.27 + Math.sin(p * 3 + c.hueJitter * 6) * 0.014;
        const px = (c.x + c.drift * p + partShift) * width;
        const py = c.y * height;
        const innerProximity = clamp(1 - Math.abs(px - cx) / (width * 0.50));
        const midCol = mixRgb([12, 19, 36], [28, 42, 68], eyeOpen * 0.65);
        const litCol = mixRgb([36, 54, 86], [244, 192, 126], eyeOpen * innerProximity);
        drawSoftCloudPuff(
          px, py, c.rx * width * 1.18, c.ry * height * 1.22,
          mixRgb(midCol, litCol, 0.35 + flashTotal * 0.35 + eyeOpen * innerProximity * 0.55),
          midCol,
          0.74,
          0.46
        );
      }

      // Active Lightning Bolts
      for (const item of activeStrikes) {
        drawBolt(item.s, item.lum, horizonY);
      }

      // 4. Foreground Churning Supercell Squall Banks (framing both flanks with silver & gold inner linings)
      for (const c of cloudClusters) {
        if (c.layer !== 1) continue;
        const partShift = c.side * eyeOpen * 0.31 + Math.cos(p * 2.5 + c.hueJitter * 5) * 0.012;
        const px = (c.x + c.drift * p * 1.15 + partShift) * width;
        const py = c.y * height;
        const rx = c.rx * width * 1.12;
        const ry = c.ry * height * 1.15;

        const darkCol = mixRgb([7, 11, 22], [16, 26, 46], eyeOpen * 0.6);
        const silverRim = mixRgb([84, 134, 198], [255, 214, 138], eyeOpen);
        drawSoftCloudPuff(px, py, rx, ry, darkCol, darkCol, 0.82, 0.50);

        // Warm lit cloud underbelly facing the storm center / lightning
        const rimX = px - c.side * rx * 0.28;
        const rimAlpha = (0.14 + flashTotal * 0.44 + eyeOpen * 0.42) * (1 - clamp(Math.abs(px - cx) / (width * 0.72)) * 0.45);
        drawSoftCloudPuff(rimX, py + ry * 0.14, rx * 0.72, ry * 0.68, silverRim, silverRim, rimAlpha, rimAlpha * 0.42);
      }

      // Craggy Obsidian Basalt Sea Cliffs
      drawCraggyCliffs(horizonY, flashTotal, eyeOpen);

      // 5. 6-Layer Harmonic Storm Ocean Swells + Specular Sun-Track Waves
      const waveCount = 6;
      for (let w = 0; w < waveCount; w++) {
        const wt = w / (waveCount - 1);
        const baseWaveY = mix(horizonY, height - 10, wt * 0.88);
        const amp = minDim * mix(0.010, 0.036, wt) * stormCalm;
        const freq = mix(0.022, 0.0085, wt);
        const waveSpeed = mix(9.5, 16.0, wt) * (1 - eyeOpen * 0.25);

        ctx.beginPath();
        ctx.moveTo(0, height);
        const pts = [];
        const stepX = Math.max(10, width / 46);
        for (let x = 0; x <= width + stepX; x += stepX) {
          const ridge =
            Math.sin(x * freq + p * waveSpeed + w * 1.4) * amp +
            Math.sin(x * freq * 2.15 - p * waveSpeed * 0.7 + w) * amp * 0.38;
          const y = baseWaveY + ridge;
          pts.push({ x, y });
          ctx.lineTo(x, y);
        }
        ctx.lineTo(width, height);
        ctx.closePath();

        const deepSea = mixRgb([8, 22, 36], [14, 54, 72], eyeOpen * 0.7 + wt * 0.3);
        const troughSea = mixRgb([3, 8, 16], [5, 18, 28], eyeOpen * 0.5);
        const wg = ctx.createLinearGradient(0, baseWaveY - amp, 0, baseWaveY + height * 0.16);
        wg.addColorStop(0, rgbStr(deepSea));
        wg.addColorStop(1, rgbStr(troughSea));
        ctx.fillStyle = wg;
        ctx.fill();

        // Crest foam arc + lightning/eye glint highlights
        ctx.save();
        ctx.beginPath();
        pts.forEach((pt, idx) => {
          if (idx === 0) ctx.moveTo(pt.x, pt.y);
          else ctx.lineTo(pt.x, pt.y);
        });
        const crestGrad = ctx.createLinearGradient(width * 0.08, 0, width * 0.92, 0);
        const foamEdge = mixRgb([125, 178, 212], [95, 186, 204], eyeOpen);
        const sunTrack = mixRgb([185, 228, 255], [255, 228, 152], eyeOpen);
        crestGrad.addColorStop(0, rgbStr(foamEdge, 0.22 + stormCalm * 0.24));
        crestGrad.addColorStop(0.5, rgbStr(sunTrack, 0.28 + eyeOpen * 0.62 + flashTotal * 0.32));
        crestGrad.addColorStop(1, rgbStr(foamEdge, 0.22 + stormCalm * 0.24));
        ctx.strokeStyle = crestGrad;
        ctx.lineWidth = mix(1.2, 2.9, wt);
        ctx.stroke();
        ctx.restore();
      }

      // Mirror Sunbeam Shimmer across center ocean track
      if (eyeOpen > 0.04) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        for (let r = 0; r < 14; r++) {
          const t = r / 13;
          const wy = mix(horizonY + 6, height - 14, t ** 1.35);
          const halfW = mix(minDim * 0.045, minDim * 0.22, t) * eyeOpen;
          const shimmer = 0.65 + 0.35 * Math.sin(p * 18 + r * 1.9);
          const rg = ctx.createLinearGradient(cx - halfW, wy, cx + halfW, wy);
          rg.addColorStop(0, 'rgba(255,212,126,0)');
          rg.addColorStop(0.5, `rgba(255,232,168,${0.40 * eyeOpen * shimmer})`);
          rg.addColorStop(1, 'rgba(255,212,126,0)');
          ctx.fillStyle = rg;
          ctx.fillRect(cx - halfW, wy - 2, halfW * 2, 4);
        }
        ctx.restore();
      }

      // Gale Rain dissolving seamlessly as Eye opens
      const rainVis = clamp(1 - smooth((p - 0.44) / 0.22));
      if (rainVis > 0.01) {
        ctx.save();
        ctx.strokeStyle = rgbStr(mixRgb([168, 212, 245], [255, 255, 255], flashTotal), (0.24 + flashTotal * 0.30) * rainVis);
        ctx.lineWidth = 1.05;
        ctx.beginPath();
        for (const r of rain) {
          const t = (r.phase + p * r.speed) % 1;
          const rx = (r.x - t * 0.22) * width;
          const ry = t * horizonY * 1.08;
          ctx.moveTo(rx, ry);
          ctx.lineTo(rx - r.len * 0.32, ry + r.len);
        }
        ctx.stroke();
        ctx.restore();
      }

      // Electrified Spray / Sunlit Mist Motes
      ctx.save();
      ctx.globalCompositeOperation = 'lighter';
      for (const sp of spray) {
        const sx = ((sp.x + sp.vx * p * 3 + 1) % 1) * width;
        const sy = ((sp.y + sp.vy * p * 2.5 + Math.sin(p * 8 + sp.phase) * 0.02 + 1) % 1) * height;
        const inEye = 1 - clamp(Math.abs(sx - cx) / (width * 0.42));
        const col = mixRgb([165, 224, 255], [255, 226, 152], eyeOpen * inEye);
        const alpha = (0.18 + eyeOpen * 0.42 + flashTotal * 0.25) * (0.4 + 0.6 * Math.abs(Math.sin(p * 7 + sp.phase)));
        ctx.fillStyle = rgbStr(col, alpha);
        ctx.beginPath();
        ctx.arc(sx, sy, sp.r, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();

      // Golden Barometer Ring Framing Orbit
      if (eyeOpen > 0.05) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        const rInner = minDim * 0.14;
        const rOuter = minDim * 0.195;
        const ringGlow = ctx.createRadialGradient(cx, brandY, rInner * 0.7, cx, brandY, rOuter * 1.45);
        ringGlow.addColorStop(0, `rgba(255,244,208,${0.16 * eyeOpen})`);
        ringGlow.addColorStop(0.55, `rgba(255,204,110,${0.22 * eyeOpen})`);
        ringGlow.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = ringGlow;
        ctx.beginPath();
        ctx.arc(cx, brandY, rOuter * 1.45, 0, Math.PI * 2);
        ctx.fill();

        ctx.strokeStyle = `rgba(255,234,174,${0.36 * eyeOpen})`;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(cx, brandY, rOuter, -Math.PI * 0.35 + p * 0.6, Math.PI * 1.15 + p * 0.6);
        ctx.stroke();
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

  window.OrbitStartupTempest = { play };
})();
