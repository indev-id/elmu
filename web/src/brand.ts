/** The name, logo and colour an admin chose under Settings. The server writes them into the page, so they are here
 *  before anything is drawn; a saved change shows after the page loads again. */
export type Look = { name: string; logo: string; wordmark: boolean; color: string }
const ELMU: Look = { name: 'Elmu', logo: '', wordmark: false, color: '' }

function read(): Look {
  try { return { ...ELMU, ...JSON.parse(document.querySelector<HTMLMetaElement>('meta[name="brand"]')?.content ?? '{}') } } catch { return ELMU }
}
export const brand = read()
/** What the system is called here, for every sentence that names it. */
export const NAME = brand.name
/** Puts that name into a sentence the server wrote. */
export const named = (text: string) => NAME === 'Elmu' ? text : text.replace(/\bElmu\b/g, () => NAME)

type Rgb = [number, number, number]
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb
const hex = (c: Rgb) => '#' + c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')
const light = (c: Rgb) => {
  const [r, g, b] = c.map((v) => { const x = v / 255; return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4 }) as Rgb
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
export const contrast = (a: string, b: string) => { const [x, y] = [light(rgb(a)), light(rgb(b))]; return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05) }
const mix = (a: string, b: string, part: number) => { const [x, y] = [rgb(a), rgb(b)]; return hex(x.map((v, i) => v + (y[i]! - v) * part) as Rgb) }
/** The colour, moved towards `to` just far enough to read on `on`. */
function readable(color: string, on: string, to: string) {
  for (let part = 0; part < 1; part += 0.05) { const c = mix(color, to, part); if (contrast(c, on) >= 4.6) return c }
  return to
}

/** The variables a colour sets: text on buttons is white, links sit on the page, so each gets a shade that reads. */
export function shades(color: string): Record<string, string> {
  if (!/^#[0-9a-f]{6}$/i.test(color)) return {}
  const fill = readable(color, '#ffffff', '#000000')
  const onDark = readable(color, '#1b1724', '#ffffff')
  return {
    '--accent': color, '--accent-lit': onDark,
    '--fill': fill, '--fill-on': mix(fill, '#000000', 0.18),
    '--violet': `light-dark(${readable(color, '#ece8f5', '#000000')}, ${onDark})`,
    '--focus': `light-dark(${fill}, ${onDark})`,
    '--halo': `color-mix(in srgb, ${color} 20%, transparent)`,
  }
}

if (brand.color) {
  document.documentElement.dataset.accent = 'on'
  for (const [k, v] of Object.entries(shades(brand.color))) document.documentElement.style.setProperty(k, v)
}
if (brand.logo) {
  const icon = document.querySelector<HTMLLinkElement>('link[rel="icon"]')
  if (icon) { icon.removeAttribute('type'); icon.href = brand.logo }
}
