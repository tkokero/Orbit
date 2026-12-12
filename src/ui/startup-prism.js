/* Expressive finite Prism choreography: sunken obsidian crystal cathedral, 3D rotating prisms splitting light into spectral cones, blooming rose window, and marble caustics. Zero external assets. */
(() => {
  function play(root, { reduced = false, duration = 6600 } = {}) {
    const stage = document.createElement('div');
    stage.className = 'startup-prism';
    stage.setAttribute('aria-hidden', 'true');
    const canvas = document.createElement('canvas');
    const brand = document.createElement('div');
    brand.className = 'prism-brand';
    brand.innerHTML =
      '<span class="prism-mark">' +
      OrbitStartup.logoSvg('prism-logo') +
      '</span><div class="prism-wordmark">Orbit</div>';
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
    const rgbStr = (c, a = 1) =>
      a >= 0.999 ? `rgb(${c[0]},${c[1]},${c[2]})` : `rgba(${c[0]},${c[1]},${c[2]},${a})`;

    let seed = 42197;
    const rand = () => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 4294967296;
    };

    const spectrum = [
      [255, 70, 118],
      [255, 178, 64],
      [238, 240, 98],
      [58, 242, 178],
      [58, 224, 255],
      [112, 134, 255],
      [232, 108, 255],
    ];

    const jewelGlass = [
      [236, 58, 102],
      [246, 176, 54],
      [46, 218, 156],
      [44, 206, 248],
      [108, 120, 250],
      [216, 98, 248],
    ];

    const motes = Array.from({ length: 96 }, () => ({
      x: 0.08 + rand() * 0.84,
      y: 0.05 + rand() * 0.68,
      r: 0.7 + rand() * 1.9,
      driftX: (rand() - 0.5) * 0.04,
      driftY: -0.02 - rand() * 0.05,
      phase: rand() * Math.PI * 2,
      hueIdx: Math.floor(rand() * spectrum.length),
    }));

    const causticRibbons = Array.from({ length: 14 }, (_, i) => ({
      lane: (i / 13) * 2 - 1,
      phase: rand() * Math.PI * 2,
      amp: 0.010 + rand() * 0.016,
      freq: 1.6 + rand() * 1.4,
      tint: spectrum[Math.floor((i / 14) * spectrum.length)],
    }));

    const octVerts = [
      [0, -1.35, 0],
      [0.82, 0, 0.42],
      [0, 0, 0.92],
      [-0.82, 0, 0.42],
      [-0.52, 0, -0.78],
      [0.52, 0, -0.78],
      [0, 1.35, 0],
    ];
    const octFaces = [
      [0, 1, 2],
      [0, 2, 3],
      [0, 3, 4],
      [0, 4, 5],
      [0, 5, 1],
      [6, 2, 1],
      [6, 3, 2],
      [6, 4, 3],
      [6, 5, 4],
      [6, 1, 5],
    ];

    function projectCrystal(cx, cy, size, rx, ry, rz, tintOffset, alpha) {
      const cosY = Math.cos(ry), sinY = Math.sin(ry);
      const cosX = Math.cos(rx), sinX = Math.sin(rx);
      const cosZ = Math.cos(rz), sinZ = Math.sin(rz);

      const transformed = octVerts.map(([vx, vy, vz]) => {
        const x1 = vx * cosY - vz * sinY;
        const z1 = vx * sinY + vz * cosY;
        const y2 = vy * cosX - z1 * sinX;
        const z2 = vy * sinX + z1 * cosX;
        const x3 = x1 * cosZ - y2 * sinZ;
        const y3 = x1 * sinZ + y2 * cosZ;
        const persp = 4.2 / (4.2 - z2);
        return { x: cx + x3 * size * persp, y: cy + y3 * size * persp, z: z2, vx: x3, vy: y3, vz: z2 };
      });

      const faces = octFaces
        .map((tri, idx) => {
          const a = transformed[tri[0]], b = transformed[tri[1]], c = transformed[tri[2]];
          const ux = b.vx - a.vx, uy = b.vy - a.vy, uz = b.vz - a.vz;
          const vx = c.vx - a.vx, vy = c.vy - a.vy, vz = c.vz - a.vz;
          const nx = uy * vz - uz * vy;
          const ny = uz * vx - ux * vz;
          const nz = ux * vy - uy * vx;
          const mag = Math.hypot(nx, ny, nz) || 1;
          const lightDot = clamp(((-nx * 0.35 - ny * 0.65 + nz * 0.66) / mag) * 0.5 + 0.5);
          return {
            a, b, c,
            zAvg: (a.z + b.z + c.z) / 3,
            front: nz > -0.1,
            shade: lightDot,
            tint: spectrum[(idx + Math.floor(tintOffset)) % spectrum.length],
          };
        })
        .sort((f1, f2) => f1.zAvg - f2.zAvg);

      ctx.save();
      for (const f of faces) {
        ctx.beginPath();
        ctx.moveTo(f.a.x, f.a.y);
        ctx.lineTo(f.b.x, f.b.y);
        ctx.lineTo(f.c.x, f.c.y);
        ctx.closePath();
        const fAlpha = alpha * (f.front ? 0.28 + f.shade * 0.42 : 0.10);
        ctx.fillStyle = `rgba(${Math.round(mix(f.tint[0], 255, f.shade * 0.68))},${Math.round(mix(f.tint[1], 255, f.shade * 0.68))},${Math.round(mix(f.tint[2], 255, f.shade * 0.68))},${fAlpha})`;
        ctx.fill();
        if (f.front) {
          ctx.strokeStyle = `rgba(255,255,255,${alpha * (0.34 + f.shade * 0.58)})`;
          ctx.lineWidth = 1.15;
          ctx.stroke();
        }
      }
      ctx.restore();
    }

    function drawGlint(x, y, radius, rot, color, alpha) {
      if (alpha <= 0.01 || radius <= 0.5) return;
      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(rot);
      ctx.globalCompositeOperation = 'lighter';
      const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, radius * 1.45);
      glow.addColorStop(0, `rgba(255,255,255,${alpha})`);
      glow.addColorStop(0.28, rgbStr(color, alpha * 0.58));
      glow.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = glow;
      ctx.beginPath();
      ctx.arc(0, 0, radius * 1.45, 0, Math.PI * 2);
      ctx.fill();

      ctx.fillStyle = `rgba(255,255,255,${alpha * 0.92})`;
      ctx.beginPath();
      for (let i = 0; i < 4; i++) {
        const ang = (i * Math.PI) / 2;
        const len = i % 2 === 0 ? radius * 1.9 : radius * 1.25;
        ctx.moveTo(Math.cos(ang - 0.14) * radius * 0.16, Math.sin(ang - 0.14) * radius * 0.16);
        ctx.lineTo(Math.cos(ang) * len, Math.sin(ang) * len);
        ctx.lineTo(Math.cos(ang + 0.14) * radius * 0.16, Math.sin(ang + 0.14) * radius * 0.16);
      }
      ctx.closePath();
      ctx.fill();
      ctx.restore();
    }

    function drawRoseWindow(cx, cy, maxR, progress, glowAlpha) {
      if (progress <= 0.01) return;
      ctx.save();
      ctx.translate(cx, cy);

      const rings = [
        { inner: 0.25, outer: 0.44, count: 12, start: 0.0, len: 0.46 },
        { inner: 0.44, outer: 0.72, count: 16, start: 0.16, len: 0.50 },
        { inner: 0.72, outer: 1.00, count: 24, start: 0.34, len: 0.56 },
      ];

      const aura = ctx.createRadialGradient(0, 0, maxR * 0.15, 0, 0, maxR * 1.24);
      aura.addColorStop(0, `rgba(255,255,255,${0.14 * glowAlpha})`);
      aura.addColorStop(0.45, `rgba(92,226,255,${0.20 * glowAlpha})`);
      aura.addColorStop(0.75, `rgba(220,104,255,${0.13 * glowAlpha})`);
      aura.addColorStop(1, 'rgba(6,10,24,0)');
      ctx.fillStyle = aura;
      ctx.beginPath();
      ctx.arc(0, 0, maxR * 1.24, 0, Math.PI * 2);
      ctx.fill();

      for (let rIdx = 0; rIdx < rings.length; rIdx++) {
        const ring = rings[rIdx];
        const rp = easeOut((progress - ring.start) / ring.len);
        if (rp <= 0.005) continue;

        const r1 = maxR * ring.inner;
        const r2 = maxR * mix(ring.inner + 0.02, ring.outer, rp);
        const step = (Math.PI * 2) / ring.count;

        for (let i = 0; i < ring.count; i++) {
          const a0 = i * step - Math.PI / 2;
          const aMid = a0 + step * 0.5;
          const a1 = a0 + step;
          const col = jewelGlass[(i + rIdx * 2) % jewelGlass.length];

          ctx.beginPath();
          ctx.moveTo(Math.cos(a0 + 0.03) * r1, Math.sin(a0 + 0.03) * r1);
          ctx.quadraticCurveTo(
            Math.cos(a0 + step * 0.14) * mix(r1, r2, 0.58),
            Math.sin(a0 + step * 0.14) * mix(r1, r2, 0.58),
            Math.cos(aMid) * r2,
            Math.sin(aMid) * r2
          );
          ctx.quadraticCurveTo(
            Math.cos(a1 - step * 0.14) * mix(r1, r2, 0.58),
            Math.sin(a1 - step * 0.14) * mix(r1, r2, 0.58),
            Math.cos(a1 - 0.03) * r1,
            Math.sin(a1 - 0.03) * r1
          );
          ctx.closePath();

          const grad = ctx.createRadialGradient(0, 0, r1, 0, 0, r2);
          grad.addColorStop(0, rgbStr(col, 0.18 * rp * glowAlpha));
          grad.addColorStop(0.55, rgbStr(col, 0.42 * rp * glowAlpha));
          grad.addColorStop(1, rgbStr(col, 0.16 * rp * glowAlpha));
          ctx.fillStyle = grad;
          ctx.fill();

          ctx.strokeStyle = `rgba(10,13,26,${0.9 * rp})`;
          ctx.lineWidth = rIdx === 2 ? 2.4 : 1.8;
          ctx.stroke();

          ctx.strokeStyle = `rgba(255,255,255,${0.32 * rp * glowAlpha})`;
          ctx.lineWidth = 0.85;
          ctx.stroke();
        }

        // Delicate ornate outer gothic cusp pearls & double lead rings
        ctx.beginPath();
        ctx.arc(0, 0, r2, 0, Math.PI * 2);
        ctx.strokeStyle = `rgba(10,12,24,${0.92 * rp})`;
        ctx.lineWidth = 3.6;
        ctx.stroke();
        ctx.strokeStyle = `rgba(204,238,255,${0.28 * rp * glowAlpha})`;
        ctx.lineWidth = 1.05;
        ctx.stroke();
      }
      ctx.restore();
    }

    function drawCathedralArches(cx, horizonY, rimGlow) {
      ctx.save();
      // Symmetrical flanking lancet stained bays in background shadow
      const bays = 3;
      const halfSpan = Math.max(width * 0.54, 440);
      for (let i = 0; i < bays; i++) {
        const k = (i + 1) / bays;
        const inset = width * 0.14 + (1 - k) * halfSpan * 0.52;
        const pierW = mix(18, 44, k);
        const archPeakY = mix(height * 0.11, -height * 0.04, k);

        for (const side of [-1, 1]) {
          const px = cx + side * inset;
          const colGrad = ctx.createLinearGradient(px - pierW * 0.5, 0, px + pierW * 0.5, 0);
          const innerEdge = side < 0 ? 1 : 0;
          colGrad.addColorStop(innerEdge, `rgba(${Math.round(mix(20, 125, rimGlow))},${Math.round(mix(28, 220, rimGlow))},${Math.round(mix(52, 255, rimGlow))},${0.26 + rimGlow * 0.34})`);
          colGrad.addColorStop(0.45, 'rgba(10,14,28,0.96)');
          colGrad.addColorStop(1 - innerEdge, 'rgba(4,6,14,0.98)');

          ctx.fillStyle = colGrad;
          ctx.fillRect(px - pierW * 0.5, archPeakY + height * 0.14, pierW, horizonY - (archPeakY + height * 0.14) + 6);

          // Triple fluted pier molding highlights
          ctx.strokeStyle = `rgba(145,222,255,${rimGlow * 0.16 * k})`;
          ctx.lineWidth = 1.1;
          ctx.beginPath();
          ctx.moveTo(px - side * pierW * 0.18, archPeakY + height * 0.16);
          ctx.lineTo(px - side * pierW * 0.18, horizonY);
          ctx.stroke();

          // Pointed groin vault rib arches rising smoothly to center ceiling boss
          for (let rib = 0; rib < 2; rib++) {
            const ctrlY = archPeakY - height * (0.04 + rib * 0.06);
            ctx.beginPath();
            ctx.moveTo(px, archPeakY + height * 0.15);
            ctx.quadraticCurveTo(px - side * inset * (0.36 + rib * 0.12), ctrlY, cx, archPeakY - height * (0.08 + rib * 0.05));
            ctx.strokeStyle = `rgba(16,22,42,${0.66 + k * 0.28})`;
            ctx.lineWidth = pierW * (rib === 0 ? 0.38 : 0.20);
            ctx.stroke();

            ctx.strokeStyle = `rgba(164,230,255,${rimGlow * (0.28 - rib * 0.1) * k})`;
            ctx.lineWidth = 1.3;
            ctx.stroke();
          }
        }
      }
      ctx.restore();
    }

    function draw(rawP) {
      const p = clamp(rawP);
      lastP = p;
      const minDim = Math.min(width, height);
      const cx = width * 0.5;
      const brandY = height <= 420 ? height * 0.44 : height * 0.455;
      const horizonY = height * 0.725;
      const prismY = brandY - minDim * 0.285;

      const vaultWake = smooth(p / 0.26);
      const beamDown = smooth((p - 0.06) / 0.18);
      const refract = easeOut((p - 0.18) / 0.22);
      const sweepBurst = Math.sin(clamp((p - 0.20) / 0.62) * Math.PI);
      const roseGrow = smooth((p - 0.42) / 0.34);
      const brandGlow = smooth((p - 0.58) / 0.20);

      // 1. Deep sapphire-obsidian cathedral chamber backdrop
      const bg = ctx.createRadialGradient(cx, brandY * 0.88, minDim * 0.05, cx, brandY, Math.max(width, height) * 0.84);
      bg.addColorStop(0, `rgb(${Math.round(mix(8, 22, refract * 0.7 + brandGlow * 0.3))},${Math.round(mix(12, 36, refract * 0.7 + brandGlow * 0.3))},${Math.round(mix(28, 72, refract * 0.8))})`);
      bg.addColorStop(0.5, 'rgb(8,12,26)');
      bg.addColorStop(1, 'rgb(4,6,14)');
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, width, horizonY);

      drawCathedralArches(cx, horizonY, vaultWake * 0.4 + refract * 0.6);

      // 2. Gothic Rose Stained-Glass Mandala
      drawRoseWindow(cx, brandY, minDim * 0.425, roseGrow, 0.64 + brandGlow * 0.36);

      // 3. Oculus Shaft pouring white beam onto raised apex prism
      if (beamDown > 0.01) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        const oculusR = minDim * 0.072;
        const ocGrad = ctx.createRadialGradient(cx, height * 0.02, 0, cx, height * 0.02, oculusR * 2.2);
        ocGrad.addColorStop(0, `rgba(255,255,255,${0.92 * beamDown})`);
        ocGrad.addColorStop(0.35, `rgba(175,240,255,${0.50 * beamDown})`);
        ocGrad.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = ocGrad;
        ctx.beginPath();
        ctx.arc(cx, height * 0.02, oculusR * 2.2, 0, Math.PI * 2);
        ctx.fill();

        const shaftEndY = mix(height * 0.02, prismY, beamDown);
        const topW = minDim * 0.016;
        const botW = minDim * 0.036;
        const shaft = ctx.createLinearGradient(cx, 0, cx, shaftEndY);
        shaft.addColorStop(0, `rgba(255,255,255,${0.80 * beamDown})`);
        shaft.addColorStop(0.7, `rgba(226,248,255,${0.66 * beamDown})`);
        shaft.addColorStop(1, `rgba(255,255,255,${0.86 * beamDown})`);
        ctx.fillStyle = shaft;
        ctx.beginPath();
        ctx.moveTo(cx - topW, 0);
        ctx.lineTo(cx + topW, 0);
        ctx.lineTo(cx + botW, shaftEndY);
        ctx.lineTo(cx - botW, shaftEndY);
        ctx.closePath();
        ctx.fill();
        ctx.restore();
      }

      // 4. Sweeping 7-Band Volumetric Spectral Rays
      const rayTargets = [];
      if (refract > 0.01) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        const spreadMax = mix(0.24, 0.90, refract);
        const beamReachY = horizonY + 12;
        const rayHeight = Math.max(10, beamReachY - prismY);

        for (let i = 0; i < spectrum.length; i++) {
          const norm = (i / (spectrum.length - 1)) - 0.5;
          const sway = Math.sin(p * Math.PI * 2.4 + i * 0.65) * 0.03;
          const angle = norm * spreadMax * 1.48 + sway;
          const targetX = cx + Math.tan(angle) * rayHeight;
          const halfSpread = minDim * mix(0.035, 0.095, refract) * (0.9 + sweepBurst * 0.35);
          const col = spectrum[i];
          const beamAlpha = (0.14 + sweepBurst * 0.16 + brandGlow * 0.07) * refract;
          rayTargets.push({ x: targetX, hw: halfSpread, col });

          const grad = ctx.createLinearGradient(cx, prismY, targetX, beamReachY);
          grad.addColorStop(0, `rgba(255,255,255,${beamAlpha * 1.15})`);
          grad.addColorStop(0.22, rgbStr(col, beamAlpha * 0.92));
          grad.addColorStop(0.85, rgbStr(col, beamAlpha * 0.58));
          grad.addColorStop(1, rgbStr(col, 0));

          ctx.fillStyle = grad;
          ctx.beginPath();
          ctx.moveTo(cx - 4, prismY);
          ctx.lineTo(cx + 4, prismY);
          ctx.lineTo(targetX + halfSpread, beamReachY);
          ctx.lineTo(targetX - halfSpread, beamReachY);
          ctx.closePath();
          ctx.fill();
        }

        // Twin bounced satellite prism dispersion beams
        for (const side of [-1, 1]) {
          const sx = cx + side * minDim * 0.31;
          const sy = brandY - minDim * 0.06;
          const sideCol = side < 0 ? spectrum[4] : spectrum[6];
          ctx.strokeStyle = rgbStr(sideCol, 0.44 * refract);
          ctx.lineWidth = minDim * 0.007;
          ctx.beginPath();
          ctx.moveTo(cx, prismY);
          ctx.lineTo(sx, sy);
          ctx.stroke();

          const floorOutX = sx + side * width * 0.24;
          const secBeam = ctx.createLinearGradient(sx, sy, floorOutX, horizonY);
          secBeam.addColorStop(0, rgbStr(sideCol, 0.30 * refract));
          secBeam.addColorStop(1, rgbStr(sideCol, 0));
          ctx.fillStyle = secBeam;
          ctx.beginPath();
          ctx.moveTo(sx - 3, sy);
          ctx.lineTo(sx + 3, sy);
          ctx.lineTo(floorOutX + minDim * 0.075, horizonY);
          ctx.lineTo(floorOutX - minDim * 0.075, horizonY);
          ctx.closePath();
          ctx.fill();
        }
        ctx.restore();
      }

      // 5. Mirror Obsidian Marble Floor + Perspective Seam Reflection + Continuous Flowing Caustics
      const floorGrad = ctx.createLinearGradient(0, horizonY, 0, height);
      floorGrad.addColorStop(0, '#070a18');
      floorGrad.addColorStop(0.45, '#050712');
      floorGrad.addColorStop(1, '#020308');
      ctx.fillStyle = floorGrad;
      ctx.fillRect(0, horizonY, width, height - horizonY);

      ctx.save();
      ctx.beginPath();
      ctx.rect(0, horizonY, width, height - horizonY);
      ctx.clip();

      ctx.strokeStyle = `rgba(165,215,255,${0.08 + vaultWake * 0.09})`;
      ctx.lineWidth = 1;
      for (let i = -7; i <= 7; i++) {
        const bx = cx + i * width * 0.14;
        ctx.beginPath();
        ctx.moveTo(cx + i * 26, horizonY);
        ctx.lineTo(bx + (bx - cx) * 1.45, height);
        ctx.stroke();
      }
      for (let r = 1; r <= 6; r++) {
        const t = (r / 6) ** 1.75;
        const ry = mix(horizonY, height, t);
        ctx.beginPath();
        ctx.moveTo(0, ry);
        ctx.lineTo(width, ry);
        ctx.stroke();
      }

      if (refract > 0.01) {
        ctx.globalCompositeOperation = 'lighter';

        // Vertical beam sheen reflections stretched cleanly across mirror floor
        for (const rt of rayTargets) {
          const sheen = ctx.createLinearGradient(rt.x, horizonY, rt.x, height);
          sheen.addColorStop(0, rgbStr(rt.col, (0.20 + sweepBurst * 0.14) * refract));
          sheen.addColorStop(0.55, rgbStr(rt.col, (0.08 + sweepBurst * 0.06) * refract));
          sheen.addColorStop(1, rgbStr(rt.col, 0));
          ctx.fillStyle = sheen;
          ctx.beginPath();
          ctx.moveTo(rt.x - rt.hw * 0.85, horizonY);
          ctx.lineTo(rt.x + rt.hw * 0.85, horizonY);
          ctx.lineTo(rt.x + rt.hw * 1.9, height);
          ctx.lineTo(rt.x - rt.hw * 1.9, height);
          ctx.closePath();
          ctx.fill();
        }

        // Rose stained-glass floor corona reflection
        const floorRose = ctx.createRadialGradient(cx, horizonY + (height - horizonY) * 0.32, 12, cx, horizonY + (height - horizonY) * 0.32, minDim * 0.56);
        floorRose.addColorStop(0, `rgba(116,238,255,${(0.22 + brandGlow * 0.16) * refract})`);
        floorRose.addColorStop(0.45, `rgba(218,108,255,${(0.14 + brandGlow * 0.10) * refract})`);
        floorRose.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = floorRose;
        ctx.fillRect(0, horizonY, width, height - horizonY);

        // Interlocking silky undulating optical caustic wave ribbons across the polished marble
        for (const c of causticRibbons) {
          const steps = 54;
          const col = c.tint;
          ctx.beginPath();
          for (let s = 0; s <= steps; s++) {
            const st = s / steps;
            const fy = mix(horizonY + 4, height + 6, st);
            const spread = mix(0.22, 0.72, st);
            const wave = Math.sin(st * c.freq * Math.PI + p * 6.5 + c.phase) * width * c.amp * (0.35 + st * 0.75);
            const fx = cx + c.lane * width * spread + wave;
            if (s === 0) ctx.moveTo(fx, fy);
            else ctx.lineTo(fx, fy);
          }
          ctx.strokeStyle = rgbStr(col, (0.14 + sweepBurst * 0.14) * refract);
          ctx.lineWidth = 7.5;
          ctx.stroke();
          ctx.strokeStyle = `rgba(255,255,255,${(0.11 + sweepBurst * 0.12) * refract})`;
          ctx.lineWidth = 1.1;
          ctx.stroke();
        }
      }

      const rim = ctx.createLinearGradient(width * 0.08, horizonY, width * 0.92, horizonY);
      rim.addColorStop(0, 'rgba(100,220,255,0)');
      rim.addColorStop(0.5, `rgba(235,248,255,${0.28 + refract * 0.48})`);
      rim.addColorStop(1, 'rgba(230,120,255,0)');
      ctx.fillStyle = rim;
      ctx.fillRect(0, horizonY - 1, width, 2);
      ctx.restore();

      // 6. Floating 3D Faceted Crystals (raised apex crown cleanly above Orbit badge)
      const crystalAlpha = smooth((p - 0.04) / 0.16);
      if (crystalAlpha > 0.01) {
        const masterBob = Math.sin(p * Math.PI * 3) * minDim * 0.01;
        projectCrystal(cx, prismY + masterBob, minDim * 0.048, 0.32 + p * 0.5, p * Math.PI * 2.2, Math.sin(p * Math.PI) * 0.16, p * 4, crystalAlpha);
        drawGlint(cx, prismY + masterBob, minDim * (0.04 + refract * 0.036), p * 1.8, [160, 244, 255], (0.35 + refract * 0.55) * crystalAlpha);

        for (const side of [-1, 1]) {
          const sx = cx + side * minDim * 0.31;
          const sy = brandY - minDim * 0.06 + Math.cos(p * Math.PI * 3 + side) * minDim * 0.015;
          projectCrystal(sx, sy, minDim * 0.034, 0.4 + p * 0.9, side * p * Math.PI * 2.6, side * 0.28, side < 0 ? 4 : 6, crystalAlpha * 0.92);
          drawGlint(sx, sy - minDim * 0.04, minDim * 0.026, -p * 2.1, side < 0 ? spectrum[4] : spectrum[6], refract * 0.80);
        }
      }

      // 7. Prismatic Illuminated Airborne Dust Motes
      ctx.save();
      ctx.globalCompositeOperation = 'lighter';
      for (const m of motes) {
        const mx = ((m.x + m.driftX * p + 1) % 1) * width;
        const my = ((m.y + m.driftY * p + 1) % 1) * horizonY;
        const twinkle = 0.45 + 0.55 * Math.sin(p * Math.PI * 6 + m.phase);
        const col = spectrum[m.hueIdx];
        const ma = twinkle * (0.16 + refract * 0.54);
        ctx.fillStyle = rgbStr(col, ma);
        ctx.beginPath();
        ctx.arc(mx, my, m.r * (0.85 + refract * 0.35), 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();

      // 8. Sanctuary Diamond Filigree Frame around Orbit Emblem
      if (brandGlow > 0.01) {
        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        const haloR = minDim * 0.25;
        const halo = ctx.createRadialGradient(cx, brandY, minDim * 0.04, cx, brandY, haloR);
        halo.addColorStop(0, `rgba(255,255,255,${0.24 * brandGlow})`);
        halo.addColorStop(0.45, `rgba(110,235,255,${0.18 * brandGlow})`);
        halo.addColorStop(0.75, `rgba(232,124,255,${0.11 * brandGlow})`);
        halo.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = halo;
        ctx.beginPath();
        ctx.arc(cx, brandY, haloR, 0, Math.PI * 2);
        ctx.fill();

        ctx.translate(cx, brandY);
        ctx.rotate(p * 0.35);
        ctx.strokeStyle = `rgba(255,255,255,${0.24 * brandGlow})`;
        ctx.lineWidth = 1.25;
        const dia = minDim * 0.145;
        ctx.beginPath();
        ctx.moveTo(0, -dia);
        ctx.lineTo(dia, 0);
        ctx.lineTo(0, dia);
        ctx.lineTo(-dia, 0);
        ctx.closePath();
        ctx.stroke();

        ctx.rotate(Math.PI / 4);
        ctx.strokeStyle = `rgba(128,240,255,${0.20 * brandGlow})`;
        ctx.strokeRect(-dia * 0.72, -dia * 0.72, dia * 1.44, dia * 1.44);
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

  window.OrbitStartupPrism = { play };
})();
