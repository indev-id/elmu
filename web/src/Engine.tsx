import { useState, type FormEvent } from 'react'
import { NAME } from './brand'
import { api, type AiRule, type WebSettings } from './api'
import { Popup } from './Marks'
import { AiRules, WebSearch } from './Policy'
import { EFFORTS, EffortPick, Logo, presetOf, short, type Effort, type Saved } from './providers'
import { Model } from './Setup'
import { Button, Chip, ConfirmButton, Field, Icon, Skeleton, Note, Select, useAction, useLoad } from './ui'
import css from './Engine.module.css'

export function Engine() {
  const { data, error, load } = useLoad(() => api<{ engines: Saved[]; rules: AiRule[]; web: WebSettings }>('/ai'), 'ai')
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState(false)
  if (error) return <Note>{error}</Note>
  if (!data) return <Skeleton kind="cards" />
  const { engines } = data
  const add = <Button onClick={() => setAdding(true)}><Icon name="plus" />Add provider</Button>
  return <><header><div><h1>AI engine</h1><p className="muted">Save as many models as you like. The primary one answers.</p></div>
      {engines.length > 0 && add}</header>
    {adding && <Popup title="Add a provider" icon="plus" wide busy={busy} onClose={() => setAdding(false)}>
      <Model action="Test and save" offerPrimary={engines.length > 0} onBusy={setBusy} next={async () => { await load(); setAdding(false) }} /></Popup>}
    {engines.length === 0 ? <section className="box stack"><div><h2>No AI provider yet</h2><p className="muted">{NAME} needs one to answer questions. Any of the big ones will do, or a model on your own machine.</p></div><div>{add}</div></section>
      : <section><h2>Saved providers</h2><ul className="engines">{engines.map((e) => <Row key={e.id} e={e} alone={engines.length === 1} load={load} />)}</ul>
      <p className={`muted ${css.hintline}`}>Effort is how hard the model thinks. Higher can be more accurate, but it is slower and costs more.</p></section>}
    {data.web && <WebSearch saved={data.web} onSaved={load} />}
    <AiRules saved={data.rules} onSaved={load} /></>
}

function Row({ e, alone, load }: { e: Saved; alone: boolean; load: () => Promise<void> }) {
  const [edit, setEdit] = useState(false)
  const [next, setNext] = useState<Effort>()
  const { busy, error, run } = useAction()
  const brand = presetOf(e)
  const effort = (v: Effort) => { setNext(v); run(async () => { await api(`/ai/${e.id}`, { effort: v }, 'PATCH'); await load() }).finally(() => setNext(undefined)) }
  const name = EFFORTS.find(([v]) => v === e.effort)![1]
  return <li className={e.is_primary ? 'engine on' : 'engine'}>
    <div className="top"><Logo of={brand} />
      <div className="who"><b title={e.model}>{short(e.model)}</b><small>{brand.name}{!brand.url && (e.kind === 'ollama' || e.kind === 'compatible') ? `, ${e.base_url}` : ''}</small></div>
      <div className={css.effort}><small>{next ? 'Testing…' : 'Effort'}</small><EffortPick label={`Effort for ${e.model}`} value={next ?? e.effort} disabled={busy} onValue={effort} /></div>
      <div className="does">{e.is_primary ? <Chip><Icon name="check" size={13} />Primary</Chip>
        : <Button kind="plain" className="btn plain small" busy={busy && !next} disabled={busy} onClick={() => run(async () => { await api(`/ai/${e.id}/primary`, {}); await load() })}>Set as primary</Button>}
        <Button kind="text" aria-haspopup="dialog" aria-label={`Edit ${e.model}`} title="Edit" onClick={() => setEdit(true)}><Icon name="pen" /></Button></div></div>
    {e.effort_ok === false && !next && <p className={`muted ${css.hintline}`}>This model does not take {name.toLowerCase()} effort, so it runs at its own setting.</p>}
    <Note>{error}</Note>
    {edit && <Edit e={e} removable={!e.is_primary || alone} load={load} close={() => setEdit(false)} />}
  </li>
}

function Edit({ e, removable, load, close }: { e: Saved; removable: boolean; load: () => Promise<void>; close: () => void }) {
  const list = useLoad(() => api<{ models: string[] }>(`/ai/${e.id}/models`), e.id)
  const [model, setModel] = useState(e.model)
  const [quick, setQuick] = useState(e.quick_model ?? '')
  const [key, setKey] = useState('')
  const { busy, error, run } = useAction()
  const names = [...new Set([e.model, ...(list.data?.models ?? [])])]
  const changed = model !== e.model || !!key || quick !== (e.quick_model ?? '')
  const submit = (ev: FormEvent) => { ev.preventDefault(); run(async () => { await api(`/ai/${e.id}`, { model, key: key || null, quick_model: quick }, 'PATCH'); await load(); close() }) }
  return <Popup title={`Edit ${short(e.model)}`} icon="pen" art={<Logo of={presetOf(e)} />} onClose={close} busy={busy}><form className="stack" onSubmit={submit}>
      <Select label={list.data || list.error ? 'Model' : 'Model, loading the list…'} value={model} onValue={setModel} options={names.map((m) => [m, short(m)])} />
      <Select label="Model for small jobs" value={quick} onValue={setQuick} options={[['', 'Same as above'], ...names.filter((m) => m !== model).map((m) => [m, short(m)] as [string, string])]}
        help="Drafting notes for tables and columns uses this. A smaller model costs less and is usually good enough." />
      {e.kind !== 'ollama' && <Field label={e.has_key ? 'Replace the API key' : 'API key, if it needs one'} type="password" autoComplete="off" value={key} onValue={setKey} placeholder={e.has_key ? 'Leave empty to keep it' : ''} />}
    <Note>{error || list.error}</Note>
    <div className="row spread"><Button type="submit" busy={busy} disabled={!changed}>Test and save</Button>
      {removable ? <ConfirmButton ask="Remove it and its key" busy={busy} onConfirm={() => run(async () => { await api(`/ai/${e.id}`, undefined, 'DELETE'); await load() })}><Icon name="trash" />Remove</ConfirmButton>
        : <small>To remove this one, make another primary first.</small>}</div>
  </form></Popup>
}
