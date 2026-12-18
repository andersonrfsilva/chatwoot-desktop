# Chatwoot Desktop

[English](../README.md) · **Português (Brasil)**

Cliente não oficial para agentes que usam o Chatwoot no Linux ou macOS, com suporte experimental ao Windows x64. Permite acompanhar a fila, responder a clientes e registrar notas privadas em uma interface própria, feita com Vue 3, Rust e Tauri 2.

**Use uma conta de teste para experimentar pré-lançamentos.** A interface está em português do Brasil. O alvo de compatibilidade é o Chatwoot 4.20.3. Em **Detalhes do contato**, clique no lápis ao lado do nome. Enter salva o nome no Chatwoot para todas as conversas do contato; Esc cancela.

## Baixar e abrir

Escolha uma versão na [lista de releases](https://github.com/andersonrfsilva/chatwoot-desktop/releases) e abra **Assets**. Se faltar o pacote de que você precisa, [compile a partir do código-fonte](#compilar-e-executar). Os arquivos **Source code** contêm apenas o código-fonte.

Nos nomes abaixo, `<tag>` é a tag da versão, incluindo o `v` inicial.

| Sistema | Arquivo e instruções |
| --- | --- |
| Linux x64 (portátil) | Nas propriedades de `Chatwoot-Desktop-<tag>-linux-x64.AppImage`, permita a execução como programa e abra o arquivo. |
| Linux x64 (Debian/Ubuntu) | Abra `Chatwoot-Desktop-<tag>-linux-x64.deb` no instalador de pacotes, instale e procure **Chatwoot Desktop** no menu de aplicativos. |
| macOS (Intel e Apple Silicon) | Extraia `Chatwoot-Desktop-<tag>-macos-universal.zip`, mova o `.app` para **Aplicativos** e abra-o pelo Finder. |
| Windows x64 (experimental) | Instale o Microsoft Edge WebView2 Runtime se necessário. Extraia todo o conteúdo de `Chatwoot-Desktop-<tag>-windows-x64.zip` e execute `chatwoot-desktop.exe` na pasta extraída. Se houver `WebView2Loader.dll`, mantenha-a junto do executável. |

Os pacotes não têm assinatura de distribuição nem notarização da Apple. Cada pacote tem um arquivo `.sha256` ao lado. Baixe os dois na mesma pasta e rode `sha256sum -c <arquivo>.sha256` no Linux, `shasum -a 256 -c <arquivo>.sha256` no macOS, ou compare `Get-FileHash <arquivo>` com o conteúdo do arquivo no PowerShell do Windows. A conferência prova que o download é o arquivo anexado à release, não quem o compilou. O sistema pode bloquear a abertura. Confira a origem do arquivo e siga a política de segurança da sua organização. Não há atualização automática por padrão. Consulte [todas as versões](https://github.com/andersonrfsilva/chatwoot-desktop/releases) para atualizar manualmente.

![Barra lateral aberta com a conta de demonstração, a navegação e o perfil da agente](screenshots/barra-lateral.webp)

*As capturas usam dados fictícios da prévia local.*

## Primeiro acesso

Você precisa de uma conta de agente com e-mail e senha. A instalação do Chatwoot deve estar na raiz de uma origem HTTPS com certificado válido e aceitar WebSocket seguro em `/cable`. Não há fluxo dedicado de SSO.

1. Em **Escolher servidor**, informe apenas a origem, por exemplo `https://atendimento.example.org`, sem o caminho de uma conta ou conversa.
2. Selecione **Verificar endereço**. Confira o domínio e a porta antes de escolher **Confirmar e reiniciar**.
3. Após o reinício, confira o destino novamente. Informe o e-mail e a senha do agente e selecione **Entrar**. Não use tokens de integração. Se solicitado, conclua a verificação em duas etapas.
4. Na fila, abra uma conversa de teste. Confira o histórico e a conta ativa antes de enviar a primeira mensagem.

Para mudar de servidor, resolva os envios pendentes, escolha **Sair da conta** e depois **Trocar servidor** na tela de entrada.

## Atendimento e limites

- **Fila:** clique no total de não lidas para colocar essas conversas no topo da página atual sem ocultar as lidas. Clique de novo para restaurar a ordem original.
- **Tamanho da fonte:** em **Configurações**, arraste o controle de 80% a 150%. Use Ctrl com +, − ou 0 para aumentar, diminuir ou restaurar o padrão. No macOS, use ⌘. O ajuste é imediato e fica salvo neste computador.
- **Mensagens:** use **Resposta** para falar com o cliente e **Nota privada** para escrever à equipe. Confira o modo antes de enviar.
- **Formatação:** selecione o texto e use a barra para aplicar negrito, itálico, tachado, código, listas ou citações. O editor envia os marcadores do WhatsApp como texto. Outros canais podem exibir os marcadores literalmente.
- **Reações do WhatsApp:** em caixas API com ponte compatível e `additional_attributes.wa_reactions: 1`, escolha uma reação na mensagem, troque ou remova. A solicitação não confirma o envio. Confira no WhatsApp antes de repetir um pedido sem confirmação. Os agentes do mesmo número compartilham a reação. A exibição depende dos eventos no histórico carregado.
- **Avatares:** a fila, a conversa e os detalhes exibem a foto do contato quando disponível no servidor do Chatwoot. Se a foto não carregar, aparecem as iniciais.
- **Suas mensagens:** passe o mouse ou use Tab para acessar **Editar mensagem** ou **Apagar**. A edição copia só o texto. Quando o Chatwoot aceita a nova mensagem, o aplicativo solicita a exclusão da original e dos anexos dela. O canal do destinatário pode manter a cópia.
- **Anexos:** em **Anexar**, escolha um JPEG, PNG ou PDF. A gravação de áudio para automaticamente após 2 minutos. Você pode revisar uma gravação válida antes de enviá-la. O envio e o download são feitos em blocos, até **40 MiB por arquivo**. O servidor ou canal pode impor um limite menor. As prévias de imagem e áudio aceitam até 5 MiB. O Active Storage precisa servir os arquivos na mesma origem do Chatwoot. O aplicativo recusa redirecionamentos para armazenamento externo.
- **Vídeos:** se o armazenamento aceitar pedidos HTTP por trechos (Range), é possível assistir a MP4 e WebM acima do limite de download. Se o servidor ignorar Range, ainda é possível assistir a vídeos de até 5 MiB. No Linux, a reprodução de H.264 pode exigir o plugin libav do GStreamer.
- **Prévias:** imagens JPEG e PNG, figurinhas WebP e vídeos MP4 e WebM carregam automaticamente quando aparecem na conversa. Clique na prévia para ocupar a janela inteira. Use **+** e **−** para ajustar o zoom da imagem ou os controles do player para assistir ao vídeo. Pressione **Esc** para voltar à conversa. A reprodução depende dos codecs do sistema.
- **Confirmação de envio incerta:** confira o histórico e a entrega antes de tentar novamente. O servidor pode ter recebido a mensagem, e o reenvio pode duplicá-la.

![Tema escuro com as não lidas no topo e uma nota privada em edição, visível apenas para a equipe](screenshots/nota-privada.webp)

### Retomar uma conversa ao trocar de conta

Selecione **Mostrar barra lateral** para conferir a conta ativa e acessar **Conversas**, **Avisos** e **Configurações**.

Conclua o envio ou remova a mídia antes de trocar de conta. Ao voltar, o aplicativo tenta restaurar a busca, a fila (até cinco avanços de página), a conversa e os rascunhos de resposta e de nota privada. A posição de leitura depende do histórico carregado.

![Fila de conversas, atendimento aberto e detalhes do contato no tema claro](screenshots/atendimento.webp)

Se a mensagem citada ainda não estiver visível no histórico carregado, **o envio da resposta fica bloqueado**. Selecione **Carregar mensagens anteriores** até a mensagem original voltar ao histórico. A citação será restaurada automaticamente. Para responder sem ela, remova a citação pendente.

## Sessão e privacidade

**Fechar a janela mantém o aplicativo ativo.** Use **Sair do aplicativo** para encerrar o processo. Em um computador compartilhado, use **Sair da conta** antes de deixar a estação.

| Dado | O que acontece neste computador |
| --- | --- |
| Sessão | Marque **Manter sessão neste computador** somente em um dispositivo de confiança. A opção depende do Secret Service no Linux, das Chaves no macOS ou do Gerenciador de Credenciais no Windows. Sem o cofre, a sessão termina ao encerrar o aplicativo. |
| Busca, posição na fila, conversa e rascunhos | O contexto de retomada fica na memória. Sair da conta, perder a sessão ou encerrar o aplicativo apaga esse contexto. |
| Preferências e envios pendentes | Tema, filtros e preferências dos painéis podem sobreviver ao reinício. Os avisos locais de envio pendente guardam identificadores, o tipo de mensagem e a referência ao histórico, sem o texto nem o arquivo. |
| Arquivos baixados | Continuam em Downloads após sair da conta. Remova-os separadamente quando não forem mais necessários. |

Em **Alertas desta conta**, **Origem dos alertas** oferece toda mensagem recebida, **Avisos do Chatwoot** (atribuição, menção, conversa nova e SLA vencido, conforme as notificações push marcadas no seu perfil do Chatwoot) ou os dois, sem repetir a mesma mensagem. A prévia continua desligada por padrão: deixe **Mostrar prévia do conteúdo na tela** desmarcado se outras pessoas puderem ver suas notificações.

## Compilar e executar

Instale os [pré-requisitos nativos do Tauri 2](https://v2.tauri.app/start/prerequisites/), Rust estável com suporte à edição 2024, Node.js 24 ou LTS mais recente e pnpm 10. No Linux, inclua WebKitGTK 4.1 e suporte a AppIndicator. No macOS, instale as ferramentas do Xcode.

Na raiz do repositório, instale as dependências e compile o executável local sem gerar um instalador:

```sh
pnpm install --frozen-lockfile
cargo fetch --locked --manifest-path src-tauri/Cargo.toml
pnpm tauri build --no-bundle -- --locked
./src-tauri/target/release/chatwoot-desktop
```

No Windows x64, instale o Microsoft Edge WebView2 Runtime para executar o cliente. Para compilar, use o Rust MSVC e o Visual Studio Build Tools com **Desenvolvimento para desktop com C++**. No PowerShell, substitua a última linha por `.\src-tauri\target\release\chatwoot-desktop.exe`. O executável avulso não oferece atualização automática.

Ao iniciar, o executável registra a edição como remetente de notificações para o usuário atual, sem criar atalho. Na primeira consulta de permissão, o Windows pode exigir um aviso de registro silencioso, sem conteúdo de conversas, removido logo em seguida. Se os alertas estiverem bloqueados, confira **Configurações → Sistema → Notificações**. O cliente não altera as permissões do Windows.

Na primeira execução, procure a tela **Escolher servidor**. Para desenvolver com a integração nativa, use `pnpm tauri dev`. O comando `pnpm dev` sozinho inicia apenas a prévia web, sem autenticação nativa.

### Verificações de desenvolvimento

Com as dependências instaladas e o componente Clippy disponível, execute na raiz do repositório:

```sh
pnpm typecheck
pnpm lint
pnpm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Use apenas dados fictícios em testes automatizados.

Para testar o executável avulso em uma sessão interativa do Windows com notificações e histórico habilitados, execute `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib unpackaged_toast_history -- --ignored --nocapture`. Não clique no aviso de teste. O teste usa uma identidade temporária e verifica se o aviso aparece no histórico e desaparece após o cancelamento.

## Relatar problemas com segurança

Para uma falha comum, abra uma issue com a revisão do cliente, o sistema operacional, a versão do Chatwoot, os passos para reproduzir com dados fictícios e os resultados esperado e observado. Remova de capturas e registros os endereços internos, nomes, contatos, mensagens, anexos, cookies, tokens e códigos de autenticação.

Se suspeitar de uma vulnerabilidade, não publique a reprodução em uma issue. Use **Security → Report a vulnerability** no GitHub, se disponível. Se a opção não aparecer, solicite um canal privado ao mantenedor sem divulgar detalhes da falha.

## Licença

A licença do projeto ainda não foi definida. A publicação do código não concede, por si só, permissão para redistribuí-lo.
