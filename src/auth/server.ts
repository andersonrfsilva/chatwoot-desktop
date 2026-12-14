export function serverOrigin(input: string) {
  // URL normaliza segmentos como /../ e oculta credenciais vazias.
  if (!/^https:\/\/[^\s/@?#\\%]+\/?$/i.test(input) || /:\/?$/.test(input)) return null
  try {
    const url = new URL(input)
    return url.port === '0' ? null : url.origin
  } catch { return null }
}

export function serverAddress(origin: string) {
  const url = new URL(origin)
  return `${url.hostname}:${url.port || '443'}`
}
