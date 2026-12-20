'use strict';
// Runs in YouTube's page context. Answer a synchronous query on this
// particular video with display metadata only. No URLs, cookies or network.
(() => {
  const levels = {tiny:144,small:240,medium:360,large:480,hd720:720,hd1080:1080,
    hd1440:1440,hd2160:2160,hd2880:2880,highres:4320};
  document.addEventListener('anydl-video-info', event => {
    const video = event.target;
    if (video.tagName !== 'VIDEO') return;
    const player = video.closest('.html5-video-player') || video.closest('#movie_player');
    if (!player || player.classList.contains('ad-showing')) return;
    const read = name => { try { return player[name]?.(); } catch { return null; } };
    const data = read('getVideoData') || {};
    const initial = window.ytInitialPlayerResponse;
    const response = read('getPlayerResponse') ||
      (player.id==='movie_player' && (!data.video_id || initial?.videoDetails?.videoId===data.video_id) ? initial : null) || {};
    const details = response.videoDetails || {};
    const id = data.video_id || details.videoId;
    if (!id || (details.videoId && details.videoId !== id) || details.isLive) return;
    const title = data.title || details.title;
    const streams = response.streamingData || {};
    const sizes = new Map();
    let audio_size = null;
    for (const f of [...(streams.formats || []), ...(streams.adaptiveFormats || [])]) {
      if (f.drmFamilies?.length || f.licenseInfos?.length) continue;
      const bytes = Number(f.contentLength) || null;
      if (f.mimeType?.startsWith('audio/')) {
        if (bytes && (!audio_size || f.mimeType.startsWith('audio/mp4'))) audio_size = bytes;
        continue;
      }
      if (!f.mimeType?.startsWith('video/')) continue;
      const height = parseInt(f.qualityLabel,10) || levels[f.quality] || f.height;
      if (height && (!sizes.has(height) || (bytes && f.mimeType.startsWith('video/mp4'))))
        sizes.set(height, {bytes, combined:!!f.audioQuality});
    }
    for (const level of read('getAvailableQualityLevels') || []) {
      const h = levels[level];
      if (h && !sizes.has(h)) sizes.set(h,{});
    }
    const qualities = Array.from(sizes, ([height,{bytes,combined}]) => ({
      height, size: combined ? bytes : bytes && audio_size ? bytes + audio_size : null
    }));
    video.setAttribute('data-anydl-info', JSON.stringify({id,title,qualities,audio_size}));
  },true);
})();
