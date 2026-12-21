// Runs before the first paint, so the chosen theme never flashes the other one. Light unless chosen otherwise.
(() => { let t = null; try { t = localStorage.getItem('theme') } catch {} if (t !== 'auto') document.documentElement.dataset.theme = t === 'dark' ? 'dark' : 'light' })()
