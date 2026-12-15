import type { Message, Reaction } from './model'

export const choices = ['👍', '❤️', '😂', '😮', '😢', '🙏', '👎', '🔥', '🎉', '👏']

type Event = Pick<Message, 'id' | 'kind' | 'deleted' | 'replyTo' | 'reaction'> & { createdAt?: number }
type State = {
  actors: Map<string, Reaction>
  requestId: number
  confirmedId: number
  timestamps: Map<string, number>
  pendingSince?: number
  pending?: string
  failed?: boolean
}

export function summarize(events: readonly Event[]) {
  const states = new Map<number, State>()
  // IDs order the private records even when REST and cable arrive out of order.
  for (const { id, replyTo, reaction, deleted, kind, createdAt } of events.filter(e => e.reaction).sort((a, b) => a.id - b.id)) {
    if (!replyTo || !reaction || deleted || kind !== 'note') continue
    let state = states.get(replyTo)
    if (!state) {
      state = { actors: new Map(), timestamps: new Map(), requestId: 0, confirmedId: 0 }
      states.set(replyTo, state)
    }
    const { kind: action, actor, emoji, request_id } = reaction
    if (action === 'request') {
      state.requestId = id
      state.pending = emoji
      state.pendingSince = createdAt
      state.failed = false
      continue
    }
    if (action === 'received') {
      if (reaction.timestamp_ms !== undefined) {
        if (reaction.timestamp_ms < (state.timestamps.get(actor) ?? 0)) continue
        state.timestamps.set(actor, reaction.timestamp_ms)
      }
    } else {
      if (!request_id) continue
      if (request_id >= state.requestId) {
        state.requestId = request_id
        state.pending = undefined
        state.pendingSince = undefined
        state.failed = action === 'failed'
      }
      if (action === 'failed' || request_id <= state.confirmedId) continue
      state.confirmedId = request_id
    }
    if (emoji) state.actors.set(actor, reaction)
    else state.actors.delete(actor)
  }
  const result = new Map<number, { chips: Map<string, string[]>; self?: string; pending?: string; pendingSince?: number; failed?: boolean }>()
  for (const [id, { actors, pending, pendingSince, failed }] of states) {
    const chips = new Map<string, string[]>()
    for (const [actor, { emoji, label }] of actors) {
      const names = chips.get(emoji) ?? []
      names.push(actor === 'self' ? 'Você' : label || 'Participante')
      chips.set(emoji, names)
    }
    result.set(id, { chips, self: actors.get('self')?.emoji, pending, pendingSince, failed })
  }
  return result
}
