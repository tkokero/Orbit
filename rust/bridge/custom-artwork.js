(() => {
  const marker = /^\/__orbit_imported_art\/([a-f0-9]{64}\.jpg)$/;
  const maxBytes = 15_000_000;
  const maxPixels = 40_000_000;

  function chooseImage() {
    return new Promise(resolve => {
      const picker = document.createElement('input');
      picker.type = 'file';
      picker.accept = '.png,.jpg,.jpeg,.webp';
      picker.hidden = true;
      const done = file => {
        picker.remove();
        resolve(file);
      };
      picker.onchange = () => done(picker.files[0]);
      picker.oncancel = () => done(null);
      document.body.append(picker);
      picker.click();
    });
  }

  function dimensions(buffer) {
    const data = new DataView(buffer);
    const end = data.byteLength;
    const text = (at, value) =>
      [...value].every((character, index) => data.getUint8(at + index) === character.charCodeAt(0));
    const still = () => { throw Error('Choose a still PNG, JPEG, or WebP image.'); };

    if (end >= 24 && data.getUint32(0) === 0x89504e47 && data.getUint32(4) === 0x0d0a1a0a) {
      for (let at = 8; at + 12 <= end;) {
        if (text(at + 4, 'acTL')) still();
        if (text(at + 4, 'IDAT')) break;
        at += 12 + data.getUint32(at);
      }
      return [data.getUint32(16), data.getUint32(20)];
    }
    if (end >= 30 && text(0, 'RIFF') && text(8, 'WEBP')) {
      if (text(12, 'VP8X')) {
        if (data.getUint8(20) & 2) still();
        const size = at => 1 + data.getUint16(at, true) + (data.getUint8(at + 2) << 16);
        return [size(24), size(27)];
      }
      if (text(12, 'VP8L') && data.getUint8(20) === 0x2f) {
        const bits = data.getUint32(21, true);
        return [1 + (bits & 0x3fff), 1 + ((bits >>> 14) & 0x3fff)];
      }
      if (text(12, 'VP8 ')) {
        return [data.getUint16(26, true) & 0x3fff, data.getUint16(28, true) & 0x3fff];
      }
    }
    if (end >= 4 && data.getUint16(0) === 0xffd8) {
      for (let at = 2; at + 4 <= end;) {
        if (data.getUint8(at++) !== 0xff) break;
        while (at < end && data.getUint8(at) === 0xff) at++;
        if (at + 3 > end) break;
        const type = data.getUint8(at++);
        if (type === 0xda || type === 0xd9) break;
        const size = data.getUint16(at);
        if (size < 2 || at + size > end) break;
        if (size >= 8 && type >= 0xc0 && type <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(type)) {
          return [data.getUint16(at + 5), data.getUint16(at + 3)];
        }
        at += size;
      }
    }
    return still();
  }

  function surface(width, height) {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d', {alpha: false});
    context.fillStyle = '#10151e';
    context.fillRect(0, 0, width, height);
    context.imageSmoothingQuality = 'high';
    return {canvas, context};
  }

  async function encode(canvas, quality) {
    const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/jpeg', quality));
    if (!blob || blob.type !== 'image/jpeg' || blob.size > 4 * 1024 * 1024) {
      throw Error('Orbit could not save the processed image.');
    }
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result.split(',')[1]);
      reader.onerror = () => reject(Error('Orbit could not read the processed image.'));
      reader.readAsDataURL(blob);
    });
  }

  function render(image, kind, crop) {
    const width = kind === 'cover' ? 320 : 1240;
    const height = kind === 'cover' ? 480 : 400;
    const {canvas, context} = surface(width, height);
    const {width: iw, height: ih} = image;
    if (crop.fit === 'cover') {
      const scale = Math.max(width / iw, height / ih);
      const sw = width / scale;
      const sh = height / scale;
      context.drawImage(image, (iw - sw) * crop.x / 100, (ih - sh) * crop.y / 100,
        sw, sh, 0, 0, width, height);
    } else {
      const scale = Math.min(width / iw, height / ih);
      const w = iw * scale;
      const h = ih * scale;
      context.drawImage(image, (width - w) * crop.x / 100, (height - h) * crop.y / 100, w, h);
    }
    return encode(canvas, 0.86);
  }

  async function readSource(url) {
    const match = marker.exec(url);
    if (!match) throw Error('Choose custom artwork first.');
    const bytes = await window.__TAURI__.core.invoke('imported_art', {file: match[1]});
    return new Blob([new Uint8Array(bytes)], {type: 'image/jpeg'});
  }

  function attach(api, call, smoke) {
    api.setArtwork = async input => {
      const {id, kind, choose, crop} = input;
      if (!['cover', 'hero'].includes(kind) || !['cover', 'contain'].includes(crop?.fit)
          || ![crop.x, crop.y].every(value => Number.isInteger(value) && value >= 0 && value <= 100)) {
        throw Error('Choose a valid artwork crop.');
      }
      if (choose && smoke) return null;
      const file = choose ? await chooseImage() : null;
      if (choose && !file) return null;

      let expectedSource;
      let blob;
      if (file) {
        if (file.size > maxBytes) throw Error('Choose an image under 15 MB.');
        const bytes = await file.arrayBuffer();
        const [width, height] = dimensions(bytes);
        if (!width || !height || width * height > maxPixels) {
          throw Error('Choose an image with at most 40 megapixels.');
        }
        blob = new Blob([bytes]);
      } else {
        expectedSource = (await api.customArtwork(id))[kind]?.source;
        blob = await readSource(expectedSource);
      }

      let image;
      try {
        image = await createImageBitmap(blob, {imageOrientation: 'from-image'});
      } catch {
        throw Error('Orbit could not open this image.');
      }
      try {
        let source;
        let cropImage = image;
        if (file) {
          const scale = Math.min(1, 2400 / image.width, 1800 / image.height);
          const {canvas, context} = surface(Math.max(1, Math.round(image.width * scale)),
            Math.max(1, Math.round(image.height * scale)));
          context.drawImage(image, 0, 0, canvas.width, canvas.height);
          source = await encode(canvas, 0.9);
          cropImage = canvas;
        }
        const rendered = await render(cropImage, kind, crop);
        return await call('artwork:set', [{id, kind, crop, source, expectedSource, render: rendered}]);
      } finally {
        image.close();
      }
    };
  }

  window.OrbitRustArtwork = {attach};
})();
