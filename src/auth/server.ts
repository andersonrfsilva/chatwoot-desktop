export function serverOrigin(input: string) {
  // URL normaliza segmentos como /../ e oculta credenciais vazias.
  if (!/^https:\/\/[^\s/@?#\\%]+\/?$/i.test(input) || /:\/?$/.test(input)) return null
  try {
    const url = new URL(input)
    const host = url.hostname
    if (!host.startsWith('[')) {
      if (/^[0-9.]+$/.test(host) && input.slice(8).split(/[:/]/, 1)[0] !== host) return null
      if (host.length > 253 || host.split('.').some(label => !/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))) return null
    }
    return url.port === '0' ? null : url.origin
  } catch { return null }
}

export function serverAddress(origin: string) {
  const url = new URL(origin)
  return `${url.hostname}:${url.port || '443'}`
}
