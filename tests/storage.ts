import { beforeEach } from 'vitest'

// Node can expose its own disabled localStorage instead of the WebView's storage.
declare const jsdom: { window: Window & typeof globalThis }
Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: jsdom.window.localStorage })
Object.defineProperty(globalThis, 'Storage', { configurable: true, value: jsdom.window.Storage })
beforeEach(() => jsdom.window.localStorage.clear())
