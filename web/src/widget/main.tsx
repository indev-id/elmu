import '@fontsource-variable/schibsted-grotesk'
import '../styles.css'
import { createRoot } from 'react-dom/client'
import { Widget } from './Widget'

document.documentElement.classList.add('in-widget')
createRoot(document.getElementById('root')!).render(<Widget />)
