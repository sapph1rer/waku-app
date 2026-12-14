(function () {
  if (window.__wk) return; window.__wk = 1;
  var RX = /\.m3u8|\.mp4|\.mpd|\.mkv|\.webm|\/hls\/|\/m3u8\/|playlist|manifest|master|\.txt(\?|$)/i;
  var BAD = /\.(js|css|png|jpe?g|gif|svg|woff2?|ttf|ico|webp|json)(\?|$)|googlesyndication|google-analytics|googletagmanager|histats|doubleclick|amung\.us|cloudflareinsights|\/cdn-cgi\/|imasdk|\/vast|preroll|pre-roll|adserver|popads|\/ads?\/|cdend\.com|\/ufa[a-z0-9]*\.mp4|advert/i;
  var top_ = (function () { try { return window.top === window; } catch (e) { return false; } })();
  function send(m) {
    try {
      if (top_) { if (window.ipc) window.ipc.postMessage(JSON.stringify(m)); }
      else window.top.postMessage({ __wk: m }, '*');
    } catch (e) {}
  }
  if (top_) {
    window.addEventListener('message', function (e) {
      if (e.data && e.data.__wk && window.ipc) window.ipc.postMessage(JSON.stringify(e.data.__wk));
    });
  }
  function rep(u, how, force) {
    if (!u || typeof u !== 'string') return;
    try { u = new URL(u, location.href).href; } catch (e) { return; }
    if (!/^https?:/.test(u)) return;
    if (BAD.test(u)) return;
    if (!force && !RX.test(u)) return;
    window.__wkN = (window.__wkN || 0) + 1;
    send({ k: 'media', url: u, page: location.href, how: how });
  }
  window.__wkRep = rep;
  window.addEventListener('error', function (e) { (window.__wkErr = window.__wkErr || []).push(String(e.message).slice(0, 120)); });
  try {
    var of = window.fetch;
    if (of) window.fetch = function (i) {
      try { rep(typeof i === 'string' ? i : (i && i.url), 'fetch'); } catch (e) {}
      return of.apply(this, arguments);
    };
  } catch (e) {}
  try {
    var oo = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (m, u) {
      try { rep(String(u), 'xhr'); } catch (e) {}
      return oo.apply(this, arguments);
    };
  } catch (e) {}
  try {
    var d = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'src');
    if (d && d.set) Object.defineProperty(HTMLMediaElement.prototype, 'src', {
      get: d.get, configurable: true,
      set: function (v) { rep(String(v), 'video', true); return d.set.call(this, v); }
    });
    var sa = Element.prototype.setAttribute;
    Element.prototype.setAttribute = function (n, v) {
      try { if (n === 'src' && (this instanceof HTMLMediaElement || this instanceof HTMLSourceElement)) rep(String(v), 'video', true); } catch (e) {}
      return sa.apply(this, arguments);
    };
  } catch (e) {}
  try {
    new PerformanceObserver(function (l) { l.getEntries().forEach(function (e) { rep(e.name, 'res'); }); })
      .observe({ type: 'resource', buffered: true });
  } catch (e) {}
  // jwplayer("x").setup({...}): read the sources out of the config
  function scan(c, depth, key) {
    if (c == null || depth > 7) return;
    if (typeof c === 'string') {
      if (/^(https?:)?\/\//.test(c) || /^\//.test(c)) rep(c, 'jw', /^(file|src|url|hls|dash|playlist|source)$/i.test(key || ''));
      return;
    }
    if (typeof c === 'object') { for (var k in c) { try { scan(c[k], depth + 1, k); } catch (e) {} } }
  }
  try {
    var real;
    Object.defineProperty(window, 'jwplayer', {
      configurable: true,
      get: function () { return real; },
      set: function (v) {
        if (typeof v !== 'function') { real = v; return; }
        real = new Proxy(v, {
          apply: function (t, self, args) {
            var p = Reflect.apply(t, self, args);
            try {
              if (p && p.setup && !p.__wk) {
                var s = p.setup; p.__wk = 1;
                p.setup = function (c) { try { scan(c, 0, ''); } catch (e) {} return s.apply(this, arguments); };
              }
            } catch (e) {}
            return p;
          }
        });
      }
    });
  } catch (e) {}
  // never make a sound
  try {
    var op = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () { try { this.muted = true; } catch (e) {} return op.apply(this, arguments); };
  } catch (e) {}
  // try to start the player (Rust calls __wkKick in the top frame; it forwards to sub-frames)
  function kick() {
    try { if (real && typeof real === 'function') { var p = real(); if (p && p.play) p.play(); } } catch (e) {}
    try { document.querySelectorAll('video').forEach(function (v) { v.muted = true; var r = v.play(); if (r && r.catch) r.catch(function () {}); }); } catch (e) {}
    try {
      var b = document.querySelector('.jw-icon-display, .vjs-big-play-button, .plyr__control--overlaid, [class*=play-button], [class*=btn-play], .play-btn, #play');
      if (b) b.click();
    } catch (e) {}
    try { for (var i = 0; i < window.frames.length; i++) window.frames[i].postMessage({ __wkkick: 1 }, '*'); } catch (e) {}
  }
  window.__wkKick = kick;
  window.addEventListener('message', function (e) { if (e.data && e.data.__wkkick) kick(); });
  window.open = function () { return null; };
})();
