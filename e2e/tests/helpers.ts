import { expect, type Page } from '@playwright/test'

export const ADMIN = { name: 'Alex Morgan', email: 'alex@trailhead.example', password: 'correct-horse-battery-staple' }
export const ADMIN_STATE = '.auth/admin.json'

/** Types a question into the message box and sends it with Enter. */
export async function ask(page: Page, text: string) {
  const box = page.getByRole('textbox', { name: 'Ask a question' })
  await box.click()
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
}

export async function signIn(page: Page, email: string, password: string) {
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill(email)
  await page.getByLabel('Password', { exact: true }).fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
}

/** With LOOKS set to a name, saves how every element on the page is drawn (its computed style) and a screenshot,
 *  under looks/<name>/. Two runs, before and after a styling change, are compared with looks-diff.mjs. */
export async function looks(page: Page, name: string) {
  const run = process.env.LOOKS
  if (!run) return
  const fs = await import('node:fs')
  await page.addStyleTag({ content: '*, *::before, *::after { transition: none !important; animation: none !important; caret-color: transparent !important; }' })
  await page.waitForTimeout(400)
  const data = await page.evaluate(() => {
    const PROPS = ['display', 'position', 'top', 'right', 'bottom', 'left', 'width', 'height', 'min-width', 'max-width', 'min-height', 'max-height',
      'margin-top', 'margin-right', 'margin-bottom', 'margin-left', 'padding-top', 'padding-right', 'padding-bottom', 'padding-left',
      'border-top-width', 'border-top-color', 'border-top-style', 'border-bottom-width', 'border-bottom-color', 'border-left-width', 'border-right-width',
      'border-top-left-radius', 'border-bottom-right-radius', 'color', 'background-color', 'background-image', 'opacity', 'box-shadow', 'outline-style',
      'font-family', 'font-size', 'font-weight', 'font-style', 'line-height', 'letter-spacing', 'text-align', 'text-transform', 'text-decoration-line',
      'white-space', 'text-overflow', 'overflow-x', 'overflow-y', 'flex-direction', 'flex-wrap', 'flex-grow', 'flex-shrink', 'flex-basis', 'align-items',
      'justify-content', 'gap', 'grid-template-columns', 'order', 'z-index', 'visibility', 'cursor', 'transform', 'filter', 'backdrop-filter', 'list-style-type',
      'object-fit', 'vertical-align', 'content']
    const path = (el: Element): string => {
      const parts: string[] = []
      for (let e: Element | null = el; e && e !== document.body; e = e.parentElement) {
        const same = e.parentElement ? [...e.parentElement.children].filter((c) => c.tagName === e!.tagName) : [e]
        parts.unshift(`${e.tagName.toLowerCase()}${same.length > 1 ? `[${same.indexOf(e)}]` : ''}`)
      }
      return parts.join('>')
    }
    const pick = (s: CSSStyleDeclaration) => Object.fromEntries(PROPS.map((p) => [p, s.getPropertyValue(p)]))
    const out: Record<string, Record<string, string>> = {}
    for (const el of [document.body, ...document.querySelectorAll('body *')]) {
      if (el.closest('svg') && el.tagName.toLowerCase() !== 'svg') continue
      const p = path(el) || 'body'
      out[p] = pick(getComputedStyle(el))
      for (const pseudo of ['::before', '::after', '::placeholder', '::marker']) {
        const s = getComputedStyle(el, pseudo)
        if (pseudo === '::placeholder' ? el.matches('input, textarea') : s.content !== 'none' && s.content !== 'normal') out[p + pseudo] = pick(s)
      }
    }
    return out
  })
  const dir = `looks/${run}`
  fs.mkdirSync(dir, { recursive: true })
  fs.writeFileSync(`${dir}/${name}.json`, JSON.stringify(data))
  await page.screenshot({ path: `${dir}/${name}.png`, fullPage: true })
}
