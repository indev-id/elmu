/*! Elmu chat widget loader. Add to a page:
 *  <script src="https://YOUR-ELMU/embed.js" data-key="w_..." async></script>
 * Optional: window.Elmu.identify(token) with a token your server signs; Elmu.open(); Elmu.close().
 * Calls made before this script loads can wait in a queue: window.Elmu = window.Elmu || []; Elmu.push(['identify', token]).
 * The chat runs in a frame from Elmu, so it cannot read this page and this page cannot read it. */
(function () {
  'use strict'
  var script = document.currentScript
  if (!script || !script.src) return
  var key = script.getAttribute('data-key') || ''
  if (!/^w_[A-Za-z0-9_-]{8,40}$/.test(key)) { console.warn('Elmu: add data-key="w_..." to the embed script.'); return }
  var base = new URL(script.src).origin
  var all = (window.__elmuWidgets = window.__elmuWidgets || {})
  if (all[key]) return
  var identity = script.getAttribute('data-identity') || null
  var queued = []
  var ready = false
  var side = 'right'
  var open = false
  var launcher = { w: 64, h: 64 }

  var frame = document.createElement('iframe')
  frame.src = base + '/embed/' + encodeURIComponent(key)
  frame.title = script.getAttribute('data-title') || 'Chat'
  frame.setAttribute('allow', 'clipboard-write')
  frame.setAttribute('referrerpolicy', 'origin')
  var css = frame.style
  // Set as important, so the page's own styles for iframes cannot move, hide or squash the chat.
  function set(prop, value) { css.setProperty(prop, value, 'important') }
  var fixed = { position: 'fixed', top: 'auto', border: '0', margin: '0', padding: '0', background: 'transparent', 'color-scheme': 'normal',
    'z-index': '2147483000', 'max-width': '100vw', 'max-height': '100vh', 'min-width': '0', 'min-height': '0', overflow: 'hidden',
    display: 'block', transform: 'none', filter: 'none', opacity: '1', 'pointer-events': 'auto', 'box-shadow': 'none', 'border-radius': '0',
    float: 'none', clip: 'auto', 'clip-path': 'none', inset: 'auto' }
  for (var p in fixed) set(p, fixed[p])
  set('bottom', '8px'); set('right', '8px'); set('width', '0'); set('height', '0'); set('visibility', 'hidden')
  all[key] = frame

  function send(msg) {
    if (!ready) { queued.push(msg); return }
    msg.elmu = 1
    frame.contentWindow && frame.contentWindow.postMessage(msg, base)
  }
  // Phones fill the screen. A page without a viewport tag reports a wide window, so the screen and touch count too.
  function full() {
    var touch = window.matchMedia && window.matchMedia('(pointer: coarse)').matches
    return window.innerWidth < 560 || (touch && Math.min(screen.width, screen.height) < 560)
  }
  function layout() {
    var f = open && full()
    set('left', side === 'left' ? (f ? '0' : '8px') : 'auto')
    set('right', side === 'right' ? (f ? '0' : '8px') : 'auto')
    if (f) {
      set('bottom', '0'); set('width', '100%'); set('height', '100%')
    } else if (open) {
      set('bottom', '8px'); set('width', '424px'); set('height', Math.max(360, Math.min(728, window.innerHeight - 16)) + 'px')
    } else {
      set('bottom', '8px'); set('width', launcher.w + 'px'); set('height', launcher.h + 'px')
    }
    send({ type: 'layout', full: f })
  }

  window.addEventListener('message', function (e) {
    if (e.source !== frame.contentWindow || e.origin !== base) return
    var d = e.data
    if (!d || d.elmu !== 1) return
    if (d.type === 'ready') {
      ready = true
      frame.contentWindow.postMessage({ elmu: 1, type: 'hello', identity: identity }, base)
      var q = queued; queued = []
      for (var i = 0; i < q.length; i++) send(q[i])
    } else if (d.type === 'state') {
      side = d.side === 'left' ? 'left' : 'right'
      open = !!d.open
      launcher = { w: Math.min(320, Math.max(40, +d.w || 64)), h: Math.min(120, Math.max(40, +d.h || 64)) }
      set('visibility', d.hidden ? 'hidden' : 'visible')
      layout()
    }
  })
  window.addEventListener('resize', function () { if (open) layout() })

  // Every widget on the page answers to window.Elmu.
  var hands = (window.__elmuHands = window.__elmuHands || [])
  hands.push({
    identify: function (token) { identity = token || null; send({ type: 'identify', identity: identity }) },
    open: function () { send({ type: 'open' }) },
    close: function () { send({ type: 'close' }) },
  })
  function each(what) { return function (arg) { for (var i = 0; i < hands.length; i++) hands[i][what](arg) } }
  // A page may have queued calls before this loaded: window.Elmu = window.Elmu || []; Elmu.push(['identify', token]).
  var early = Array.isArray(window.Elmu) ? window.Elmu : []
  var api = window.Elmu = Array.isArray(window.Elmu) || !window.Elmu ? {} : window.Elmu
  /** Says who the visitor is, with a short-lived token your server signs. Pass null when they sign out. */
  api.identify = each('identify')
  api.open = each('open')
  api.close = each('close')
  api.push = function (c) { if (c && typeof api[c[0]] === 'function' && c[0] !== 'push') api[c[0]](c[1]) }
  for (var j = 0; j < early.length; j++) api.push(early[j])

  // Outside the body, so a page that restyles or replaces its body leaves the chat alone.
  function mount() { (document.documentElement || document.body).appendChild(frame) }
  if (document.documentElement) mount(); else document.addEventListener('DOMContentLoaded', mount)
})()
