import { createApp, defineComponent, h, ref } from 'vue'
import Workspace from '../src/chat/Workspace.vue'
import type { Conversation, QueueQuery, ThreadData } from '../src/chat/model'
import '../src/style.css'

if (import.meta.env.DEV) {
  const theme = new URLSearchParams(location.search).get('theme')
  document.documentElement.dataset.theme = theme === 'dark' || theme === 'light' ? theme : 'system'
  const inboxes = [{ id: 1, name: 'WhatsApp · Suporte' }, { id: 2, name: 'E-mail · Financeiro' }, { id: 3, name: 'Chat · Comercial' }]
  const assignees = [{ id: 1, name: 'Marina Costa' }, { id: 2, name: 'Ivo Ramos' }]
  const sample = [
    { id: 1042, name: 'Ana Martins', inbox: inboxes[0].name, preview: 'Ótimo, vou testar agora. Obrigada!', time: '10:42', unread: 2 },
    { id: 1041, name: 'Rafael Mendes', inbox: inboxes[1].name, preview: 'Podem conferir o vencimento da fatura?', time: '10:36', unread: 1 },
    { id: 1040, name: 'Clara Nogueira', inbox: inboxes[2].name, preview: 'Gostaria de conhecer o plano para equipes.', time: '10:21', unread: 0 },
    { id: 1038, name: 'Pedro Almeida', inbox: inboxes[0].name, preview: 'Já consegui acessar, valeu pela ajuda.', time: '09:58', unread: 0 },
    { id: 1037, name: 'Luciana Freitas', inbox: inboxes[1].name, preview: 'Encaminhei os dados do pedido.', time: '09:43', unread: 3 },
    { id: 1036, name: 'Diego Oliveira', inbox: inboxes[0].name, preview: 'Ainda aparece uma mensagem de erro.', time: '09:25', unread: 0 },
    { id: 1034, name: 'Júlia Santos', inbox: inboxes[2].name, preview: 'Podemos conversar amanhã de manhã?', time: '08:50', unread: 0 },
    { id: 1033, name: 'Hugo Ferreira', inbox: inboxes[1].name, preview: 'Recebi a segunda via por e-mail.', time: 'Ontem', unread: 0 },
  ]
  const rows = ref<Conversation[]>(sample.map((row, index) => ({ ...row, status: index === 2 || index === 5 ? 'pending' : 'open', canReply: index !== 5 })))
  const threads = ref<Record<number, ThreadData>>(Object.fromEntries(sample.map(row => [row.id, { state: 'ready', messages: [{ id: row.id * 10, author: row.name, kind: 'incoming', text: row.preview, day: 'Hoje, 13 de dezembro', time: row.time }] }])))
  threads.value[1042] = {
    state: 'ready',
    messages: [
      { id: 1, kind: 'activity', author: '', text: 'Atendimento atribuído a Marina Costa', day: 'Hoje, 13 de dezembro', time: '10:29' },
      { id: 2, kind: 'incoming', author: 'Ana Martins', text: 'Bom dia! Troquei de computador e agora não consigo entrar no portal. Aparece “dispositivo não reconhecido”.', day: 'Hoje, 13 de dezembro', time: '10:31' },
      { id: 3, kind: 'outgoing', author: 'Marina Costa', text: 'Bom dia, Ana! Você ainda tem acesso ao e-mail cadastrado? Posso te orientar na confirmação do novo dispositivo.', day: 'Hoje, 13 de dezembro', time: '10:33' },
      { id: 4, kind: 'incoming', author: 'Ana Martins', text: 'Tenho sim, é o mesmo e-mail de sempre.', day: 'Hoje, 13 de dezembro', time: '10:35' },
      { id: 7, kind: 'note', senderId: 2, author: 'Ivo Ramos', text: 'O cadastro já foi conferido.', day: 'Hoje, 13 de dezembro', time: '10:38' },
      { id: 5, kind: 'note', senderId: 1, author: 'Marina Costa', text: 'Orientação enviada. Aguardando a confirmação do acesso antes de encerrar.', day: 'Hoje, 13 de dezembro', time: '10:40' },
      { id: 6, kind: 'incoming', author: 'Ana Martins', text: 'Ótimo, vou testar agora. Obrigada!', day: 'Hoje, 13 de dezembro', time: '10:42' },
    ],
    contact: { email: 'ana.martins@example.test', phone: '(00) 90000-0042', team: 'Suporte técnico', assignee: 'Marina Costa', labels: ['Acesso', 'Portal do cliente'], history: [
      { id: 982, subject: 'Atualização de cadastro', date: '27 nov.', status: 'Resolvida' },
      { id: 901, subject: 'Primeiro acesso ao portal', date: '12 nov.', status: 'Resolvida' },
    ] },
  }
  let nextId = 20000
  const query = ref<QueueQuery>({ search: '', inboxId: null, filter: 'all' })
  const shellNotice = ref('')
  createApp(defineComponent(() => () => h('div', [
    shellNotice.value ? h('div', { class: 'diagnostics' }, [h('main', { class: 'frame' }, [h('p', shellNotice.value), h('button', { onClick: () => { shellNotice.value = '' } }, 'Voltar à prévia')])]) : h(Workspace, {
      session: { userId: 1, name: 'Marina Costa', accountId: 1, accounts: [{ id: 1, name: 'Demonstração' }], generation: 1, persistent: false },
      initialConversationId: 1042, connection: 'online', queueState: 'ready', inboxes, threads: threads.value, assignees,
      rows: rows.value.filter((row, index) =>
        (query.value.filter !== 'pending' || row.status === 'pending') && (query.value.filter !== 'mine' || index % 2 === 0) &&
        (!query.value.inboxId || inboxes.find(inbox => inbox.id === query.value.inboxId)?.name === row.inbox) &&
        `${row.name} ${row.preview} ${row.id}`.toLocaleLowerCase('pt-BR').includes(query.value.search.trim().toLocaleLowerCase('pt-BR'))),
      notices: [{ id: 1, text: 'Prévia local com dados sintéticos. Nenhuma conexão ao atendimento real.' }],
      onQueue: value => { query.value = value },
      onDiagnostics: () => { shellNotice.value = 'O diagnóstico do sistema está disponível no aplicativo, fora da prévia.' },
      onLogout: () => { shellNotice.value = 'Nenhuma sessão autenticada nesta prévia sintética.' },
      actions: {
        send: async intent => {
          const thread = threads.value[intent.conversationId]
          threads.value[intent.conversationId] = { ...thread, messages: [...thread.messages, { id: nextId++, kind: intent.private ? 'note' : 'outgoing', author: 'Marina Costa', text: intent.text, day: 'Hoje, 13 de dezembro', time: '10:43' }] }
        },
        resolve: async id => { const row = rows.value.find(item => item.id === id); if (row) row.status = 'resolved' },
        transfer: async (id, assigneeId) => {
          const contact = threads.value[id]?.contact
          const assignee = assignees.find(item => item.id === assigneeId)
          if (contact && assignee) contact.assignee = assignee.name
          else throw new Error('Contato sintético indisponível')
        },
      },
    }),
  ]))).mount('#app')
}
