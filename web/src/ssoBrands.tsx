import google from './logos/google.svg?raw'
import microsoft from './logos/microsoft.svg?raw'
import okta from './logos/okta.svg?raw'
import { Icon } from './ui'

/** The company sign-in providers Elmu knows by name. Any other OpenID Connect provider is "other". */
export type SsoKind = 'google' | 'microsoft' | 'okta' | 'other'
export const SSO_NAMES: Record<SsoKind, string> = { google: 'Google', microsoft: 'Microsoft', okta: 'Okta', other: 'Company account' }
const LOGOS: Partial<Record<SsoKind, string>> = { google, microsoft, okta }

/** The provider's own logo, as its sign-in buttons show it. */
export const SsoLogo = ({ kind, size = 18 }: { kind?: string; size?: number }) => {
  const art = LOGOS[kind as SsoKind]
  return art
    ? <span className="ssologo" style={{ width: size, height: size }} aria-hidden dangerouslySetInnerHTML={{ __html: art }} />
    : <span className="ssologo" style={{ width: size, height: size }} aria-hidden><Icon name="lock" size={size} /></span>
}
