const byId = (id) => document.getElementById(id);
const ICONS = { play: 'M6 3v18l15-9z', pause: 'M5 3h5v18H5zM14 3h5v18h-5z' };

function setTrack(track) {
  byId('title').textContent = track.active ? track.title : 'Nothing playing';
  byId('artist').textContent = track.active ? track.artist : '';
  byId('toggle').setAttribute('d', track.playing ? ICONS.pause : ICONS.play);
}

function setArt(art) {
  for (const image of document.querySelectorAll('img')) {
    image.classList.toggle('ready', Boolean(art));
    if (art) image.src = art;
  }
}

// Bright covers are dimmed so the clock and lyrics stay readable.
byId('cover').addEventListener('load', () => {
  const small = new OffscreenCanvas(16, 16).getContext('2d');
  small.drawImage(byId('cover'), 0, 0, 16, 16);
  const { data } = small.getImageData(0, 0, 16, 16);
  let light = 0;
  for (let i = 0; i < data.length; i += 4) light += (0.21 * data[i] + 0.72 * data[i + 1] + 0.07 * data[i + 2]) / 255 / 256;
  byId('art').style.filter = `brightness(${Math.min(1, 0.33 / light)})`;
});

function tick() {
  const now = new Date();
  byId('date').textContent = now.toLocaleDateString('en-US', { weekday: 'short', month: 'short', day: 'numeric' });
  byId('time').textContent = `${now.getHours()}:${String(now.getMinutes()).padStart(2, '0')}`;
}

document.querySelectorAll('[data-command]').forEach((button) => {
  button.addEventListener('click', () => setup.command(button.dataset.command));
});
byId('close').addEventListener('click', setup.closePlayer);
addEventListener('keydown', (event) => {
  if (event.key === 'Escape') setup.closePlayer();
});
tick();
setInterval(tick, 1000);
setup.on('track', setTrack);
setup.on('art', setArt);
setup.snapshot().then((s) => { setTrack(s.track); setArt(s.art); });
