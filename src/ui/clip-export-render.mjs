/* Feed decoded samples in timestamp order, keeping muxer buffering bounded. */
function fadeGainAt(time, total, fadeIn, fadeOut) {
 let gain = 1;
 if (fadeIn > 0 && time < fadeIn) gain = Math.min(gain, Math.max(0, time / fadeIn));
 if (fadeOut > 0 && total - time < fadeOut) gain = Math.min(gain, Math.max(0, (total - time) / fadeOut));
 return gain;
}

export async function renderCuts({
 m, input, output, ranges, signal, onProgress = () => {},
 mute = false, framing, volume = 1, fadeIn = 0, fadeOut = 0, quality = 'high'
}) {
 const videos = await input.getVideoTracks(), audios = await input.getAudioTracks();
 if (videos.length !== 1 || audios.length > 1) throw Error('This editor supports one video track and one mixed audio track.');
 if (!await videos[0].canDecode() || (!mute && audios.length && !await audios[0].canDecode())) throw Error('This computer cannot decode all the selected tracks.');
 const bitrate = quality === 'low' ? m.QUALITY_LOW : quality === 'medium' ? m.QUALITY_MEDIUM : m.QUALITY_HIGH;
 const video = new m.VideoSampleSource({codec: 'avc', bitrate, transform: framing});
 const audio = !mute && audios.length ? new m.AudioSampleSource({codec: 'aac', bitrate}) : null;
 output.addVideoTrack(video);
 if (audio) output.addAudioTrack(audio);
 await output.start();
 const total = ranges.reduce((n, r) => n + r.end - r.start, 0);
 const baseGain = Math.max(0, Math.min(2, Number.isFinite(volume) ? volume : 1));
 const safeFadeIn = total > 0 ? Math.min(Math.max(0, fadeIn || 0), total * 0.45) : 0;
 const safeFadeOut = total > 0 ? Math.min(Math.max(0, fadeOut || 0), total * 0.45) : 0;
 let fadeCanvas, fadeCtx;
 let offset = 0;
 const check = () => { if (signal.aborted) throw Error('Export cancelled.'); };
 try {
  for (const range of ranges) {
   check();
   const v = new m.VideoSampleSink(videos[0]).samples(range.start, range.end);
   const a = audio ? new m.AudioSampleSink(audios[0]).samples(range.start, range.end) : null;
   let vr, ar;
   try {
    [vr, ar] = await Promise.all([v.next(), a ? a.next() : Promise.resolve({done: true})]);
    while (!vr.done || !ar.done) {
     check();
     const isVideo = ar.done || !vr.done && vr.value.timestamp <= ar.value.timestamp;
     const iterator = isVideo ? v : a, row = isVideo ? vr : ar, sample = row.value;
     try {
      if (isVideo) {
       const start = Math.max(range.start, sample.timestamp), end = Math.min(range.end, sample.timestamp + sample.duration);
       if (end > start) {
        const outTime = offset + start - range.start, outDur = end - start;
        const fade = fadeGainAt(outTime + outDur * 0.5, total, safeFadeIn, safeFadeOut);
        if (fade < 0.995 && typeof document !== 'undefined' && sample.draw) {
         const w = sample.displayWidth, h = sample.displayHeight;
         if (!fadeCanvas || fadeCanvas.width !== w || fadeCanvas.height !== h) {
          fadeCanvas = document.createElement('canvas');
          fadeCanvas.width = w;
          fadeCanvas.height = h;
          fadeCtx = fadeCanvas.getContext('2d');
         }
         fadeCtx.globalAlpha = 1;
         fadeCtx.fillStyle = '#000';
         fadeCtx.fillRect(0, 0, w, h);
         fadeCtx.globalAlpha = fade;
         sample.draw(fadeCtx, 0, 0, w, h);
         fadeCtx.globalAlpha = 1;
         const pixels = fadeCtx.getImageData(0, 0, w, h).data;
         const faded = new m.VideoSample(pixels, {format: 'RGBA', codedWidth: w, codedHeight: h, timestamp: outTime, duration: outDur});
         try { await video.add(faded); } finally { faded.close(); }
        } else {
         sample.setTimestamp(outTime);
         sample.setDuration(outDur);
         await video.add(sample);
        }
        onProgress(Math.min(1, (outTime + outDur) / total));
       }
      } else {
       const first = Math.max(0, Math.ceil((range.start - sample.timestamp) * sample.sampleRate));
       const last = Math.min(sample.numberOfFrames, Math.ceil((range.end - sample.timestamp) * sample.sampleRate));
       if (last > first) {
        const trimmed = sample.trim(first, last);
        try {
         const outTime = Math.max(offset, offset + sample.timestamp + first / sample.sampleRate - range.start);
         const frames = trimmed.numberOfFrames, channels = trimmed.numberOfChannels, rate = trimmed.sampleRate;
         const needsProcess = Math.abs(baseGain - 1) > 0.005 || safeFadeIn > 0 && outTime < safeFadeIn || safeFadeOut > 0 && outTime + frames / rate > total - safeFadeOut;
         if (needsProcess && frames > 0 && channels > 0) {
          const data = new Float32Array(frames * channels);
          for (let ch = 0; ch < channels; ch++) {
           const view = data.subarray(ch * frames, (ch + 1) * frames);
           trimmed.copyTo(view, {planeIndex: ch, format: 'f32-planar'});
           for (let i = 0; i < frames; i++) {
            const gain = baseGain * fadeGainAt(outTime + i / rate, total, safeFadeIn, safeFadeOut);
            view[i] = Math.max(-1, Math.min(1, view[i] * gain));
           }
          }
          const processed = new m.AudioSample({format: 'f32-planar', sampleRate: rate, numberOfChannels: channels, timestamp: outTime, data});
          try { await audio.add(processed); } finally { processed.close(); }
         } else {
          trimmed.setTimestamp(outTime);
          await audio.add(trimmed);
         }
        } finally { trimmed.close(); }
       }
      }
     } finally {
      sample.close();
      if (isVideo) vr = {done: true}; else ar = {done: true};
     }
     const next = await iterator.next();
     if (isVideo) vr = next; else ar = next;
    }
   } finally {
    if (vr && !vr.done) vr.value.close();
    if (ar && !ar.done) ar.value.close();
    await v.return();
    if (a) await a.return();
   }
   offset += range.end - range.start;
  }
  check();
  video.close();
  audio?.close();
  await output.finalize();
  onProgress(1);
 } catch (e) {
  await output.cancel().catch(() => {});
  throw e;
 }
}
