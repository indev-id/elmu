import { useEffect, useState, type CSSProperties, type FormEvent, type ReactNode } from 'react'
import { api } from './api'
import { shades, type Look } from './brand'
import { Backdrop, Button, Chip, ConfirmButton, Copyright, ElmuArt, Field, Icon, Note, OwnBrand, Skeleton, Switch, packed, useAction, useLoad } from './ui'
import shared from './Settings.module.css'
import css from './BrandPage.module.css'

export type BrandData = { name: string; logo: string; wordmark: boolean; color: string }
const PLAIN: BrandData = { name: '', logo: '', wordmark: false, color: '' }
const SAVED = 'brand-saved'
const COLORS: [string, string][] = [['#0f766e', 'Teal'], ['#1d4ed8', 'Blue'], ['#15803d', 'Green'], ['#c2410c', 'Orange'], ['#be123c', 'Red'], ['#334155', 'Slate']]

/** Fits a picture into what the logo's places need, keeping its shape, as a data: URL. */
async function fitLogo(file: File): Promise<{ logo: string; wide: boolean }> {
  const url = URL.createObjectURL(file)
  try {
    const img = new Image()
    img.src = url
    await img.decode()
    const scale = Math.min(480 / img.naturalWidth, 128 / img.naturalHeight, 1)
    const c = document.createElement('canvas')
    c.width = Math.max(1, Math.round(img.naturalWidth * scale))
    c.height = Math.max(1, Math.round(img.naturalHeight * scale))
    c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height)
    return { logo: packed(c), wide: c.width > c.height * 1.8 }
  } catch { throw new Error('That file is not an image this browser can read.') }
  finally { URL.revokeObjectURL(url) }
}

/** The name, logo and colour of this copy. Saving loads the page again, as they are part of the page itself. */
export function BrandPage({ back }: { back: ReactNode }) {
  const saved = useLoad(() => api<BrandData>('/brand'), 'brand')
  const [draft, setDraft] = useState<BrandData>()
  const [done, setDone] = useState(() => { try { return sessionStorage.getItem(SAVED) ?? '' } catch { return '' } })
  useEffect(() => { try { sessionStorage.removeItem(SAVED) } catch { /* private window */ } }, [])
  const { busy, error, run, setError } = useAction()
  const head = <header><div>{back}<h1>Branding</h1><p className="muted">Give the system your own name, logo and colour. Everyone sees them, on the sign-in page too.</p></div></header>
  if (!saved.data) return <>{head}{saved.error ? <Note>{saved.error}</Note> : <Skeleton kind="list" />}</>
  const b = draft ?? saved.data
  const set = (part: Partial<BrandData>) => { setDraft({ ...b, ...part }); setDone(''); setError('') }
  const dirty = (Object.keys(PLAIN) as (keyof BrandData)[]).some((k) => b[k] !== saved.data![k])
  const own = (Object.keys(PLAIN) as (keyof BrandData)[]).some((k) => saved.data![k] !== PLAIN[k])
  const again = (say: string) => { try { sessionStorage.setItem(SAVED, say) } catch { /* private window */ } location.reload() }
  const save = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/brand', b, 'PUT'); again('Saved. This is what everyone sees now.') }) }
  const pick = (f?: File) => { if (f) void fitLogo(f).then(({ logo, wide }) => set({ logo, wordmark: wide }), (e: Error) => setError(e.message)) }
  return <>{head}
    <div className={css.sides}>
      <form className={`stack wide-gap ${shared.panel}`} onSubmit={save}>
        <Field label="System name" maxLength={40} placeholder="Elmu" value={b.name} onValue={(name) => set({ name })}
          help="Used wherever the system names itself, and by the AI in its answers. Your organisation’s name is under Workspace." />
        <div className="field"><label>Logo</label>
          <div className={css.logo}><span className={css.tile} style={(b.color ? shades(b.color) : VIOLET) as CSSProperties}><Preview look={b} art={b.wordmark ? 'logo' : 'mark'} /></span>
            <div className="row"><label className="btn plain small"><Icon name="image" size={14} />{b.logo ? 'Change logo' : 'Upload a logo'}<input type="file" accept="image/png,image/jpeg,image/webp" className="sr" onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; pick(f) }} /></label>
              {b.logo && <Button kind="text" className="btn text small" onClick={() => set({ logo: '', wordmark: false })}>Remove logo</Button>}</div></div>
          <small>PNG, JPEG or WebP. One with a clear background works best, as it shows on light and dark. It is also the browser tab’s icon.</small></div>
        {b.logo && <Switch on={b.wordmark} onChange={(wordmark) => set({ wordmark })} label="The logo includes the name">The logo already includes the name, so don’t write it again</Switch>}
        <div className="field"><label htmlFor="brand-color">Colour</label>
          <div className={css.colors} role="group" aria-label="Colours">
            <button type="button" className={css.swatch} style={{ background: '#4f1787' }} aria-label="Elmu violet" title="Elmu violet" aria-pressed={!b.color} onClick={() => set({ color: '' })} />
            {COLORS.map(([c, name]) => <button key={c} type="button" className={css.swatch} style={{ background: c }} aria-label={name} title={name} aria-pressed={b.color === c} onClick={() => set({ color: c })} />)}
            <input id="brand-color" type="color" value={b.color || '#4f1787'} onChange={(e) => set({ color: e.target.value })} title="Any other colour" /></div>
          <small>For buttons, links and the backdrop. It is made a little darker or lighter where text needs it.</small></div>
        <Note>{error}</Note><Note tone="good">{done}</Note>
        <div className="row"><Button type="submit" busy={busy} disabled={!dirty || busy}>Save</Button>
          {dirty && <Button kind="text" disabled={busy} onClick={() => setDraft(undefined)}>Cancel</Button>}
          {own && !dirty && <ConfirmButton ask="Go back to Elmu’s look" busy={busy} onConfirm={() => run(async () => { await api('/brand', undefined, 'DELETE'); again('Back to Elmu’s own name, logo and colour.') })}>Reset…</ConfirmButton>}</div>
      </form>
      <section className={css.previews} aria-label="Preview"><h2>Preview {dirty && <Chip tone="orange">Not saved yet</Chip>}</h2>
        <Mock look={b} scheme="light" /><Mock look={b} scheme="dark" />
        <p className="muted">The © Elmu line stays at the foot of the pages, with a link to its source code.</p></section>
    </div>
  </>
}

function Preview({ look, art }: { look: BrandData; art: 'logo' | 'mark' }) {
  const own = look.logo || (look.name.trim() && look.name.trim() !== 'Elmu')
  return own ? <OwnBrand look={{ ...look, name: look.name.trim() || 'Elmu' } satisfies Look} art={art} /> : <ElmuArt art={art} />
}

// Elmu's own, for a preview inside a page that already has another colour.
const VIOLET = { '--fill': 'light-dark(#4f1787, #7a3fd0)', '--violet': 'light-dark(#4f1787, #bda0f2)' }

/** The sign-in page in small, in one theme. */
function Mock({ look, scheme }: { look: BrandData; scheme: 'light' | 'dark' }) {
  const vars = { ...(look.color ? shades(look.color) : VIOLET), colorScheme: scheme } as CSSProperties
  return <div className={css.mock} style={vars} data-theme={scheme} data-accent={look.color ? 'on' : 'off'} role="img" aria-label={`The sign-in page, ${scheme}`}>
    <div className={css.left}><Preview look={look} art="logo" /><b>Welcome back</b><i /><i /><span className={css.button}>Sign in</span><Copyright /></div>
    <div className={css.right}><Backdrop tall /></div>
  </div>
}
