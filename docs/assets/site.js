// Site behaviour: phone menu, recorded clips, latest version numbers.
{
  document.documentElement.classList.remove('no-js');

  const nav = document.querySelector('.site-nav');
  const menuBtn = nav.querySelector('.menu-btn');
  const setMenu = (open) => {
    nav.classList.toggle('open', open);
    menuBtn.setAttribute('aria-expanded', open);
  };
  menuBtn.addEventListener('click', () => setMenu(!nav.classList.contains('open')));
  nav.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { setMenu(false); menuBtn.focus(); }
  });

  // Clips download and play only while they are on screen. Someone who asked
  // for less motion, or to save data, gets the still picture and a Play button.
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches || navigator.connection?.saveData;
  const clips = [...document.querySelectorAll('video[data-clip]')];
  const play = (video) => video.play().catch(() => {});

  const watcher = 'IntersectionObserver' in window && !still
    ? new IntersectionObserver((entries) => {
        for (const { target, isIntersecting } of entries) {
          if (isIntersecting && !target.dataset.paused) play(target);
          else target.pause();
        }
      }, { threshold: 0.3 })
    : null;

  for (const video of clips) {
    video.controls = false;
    const shot = video.closest('.shot');
    if (shot) {
      const ctl = document.createElement('div');
      ctl.className = 'ctl';
      const toggle = document.createElement('button');
      toggle.type = 'button';
      toggle.textContent = 'Play';
      toggle.addEventListener('click', () => {
        if (video.paused) { delete video.dataset.paused; play(video); }
        else { video.dataset.paused = '1'; video.pause(); }
      });
      ctl.append(toggle);
      if (video.requestFullscreen || video.webkitEnterFullscreen) {
        const full = document.createElement('button');
        full.type = 'button';
        full.textContent = 'Full screen';
        full.addEventListener('click', () => {
          play(video);
          if (video.requestFullscreen) video.requestFullscreen().catch(() => {});
          else video.webkitEnterFullscreen();
        });
        ctl.append(full);
      }
      video.parentElement.append(ctl);
      const sync = () => {
        toggle.textContent = video.paused ? 'Play' : 'Pause';
        shot.classList.toggle('playing', !video.paused);
      };
      video.addEventListener('play', sync);
      video.addEventListener('pause', sync);
    }
    watcher?.observe(video);
  }

  // Latest version next to each download. Without it the links still work.
  const slots = [...document.querySelectorAll('[data-version]')];
  if (slots.length) {
    const KEY = 'capydeploy-versions';
    const show = (v) => slots.forEach((el) => {
      const tag = v[el.dataset.version];
      if (tag) el.textContent = `Latest: ${tag}`;
    });
    const latest = (repo) =>
      fetch(`https://api.github.com/repos/lobinuxsoft/${repo}/releases/latest`)
        .then((r) => (r.ok ? r.json() : null))
        .then((d) => d?.tag_name ?? null)
        .catch(() => null);
    let cached = null;
    try { cached = JSON.parse(sessionStorage.getItem(KEY)); } catch { /* storage blocked */ }
    if (cached && Date.now() - cached.ts < 5 * 60 * 1000) show(cached);
    else {
      Promise.all([latest('capydeploy'), latest('decky-capydeploy')]).then(([main, decky]) => {
        show({ main, decky });
        try { sessionStorage.setItem(KEY, JSON.stringify({ main, decky, ts: Date.now() })); } catch { /* storage blocked */ }
      });
    }
  }
}
