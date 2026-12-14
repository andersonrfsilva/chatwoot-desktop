# Chatwoot Desktop

Cliente não oficial para agentes que usam o Chatwoot no Linux ou macOS. Permite acompanhar a fila, responder a clientes e registrar notas privadas em uma interface própria, feita com Vue 3, Rust e Tauri 2.

**RC7 em homologação.** O alvo de compatibilidade é o Chatwoot 4.20.3. Para avaliar esta versão, [compile o aplicativo](#compilar-e-executar) e use uma conta de teste. Não há canal de atualização configurado por padrão.

## Primeiro acesso

Você precisa de uma conta de agente com e-mail e senha. A instalação do Chatwoot deve estar na raiz de uma origem HTTPS com certificado válido e aceitar WebSocket seguro em `/cable`. Não há fluxo dedicado de SSO.

1. Em **Escolher servidor**, informe apenas a origem, por exemplo `https://atendimento.example.org`, sem o caminho de uma conta ou conversa.
2. Selecione **Verificar endereço**. Confira o domínio e a porta antes de escolher **Confirmar e reiniciar**.
3. Após o reinício, confira o destino novamente. Informe o e-mail e a senha do agente e selecione **Entrar**. Não use tokens de integração. Se solicitado, conclua a verificação em duas etapas.
4. Na fila, abra uma conversa de teste. Confira o histórico e a conta ativa antes de enviar a primeira mensagem.

Para mudar de servidor, resolva os envios pendentes, escolha **Sair da conta** e depois **Trocar servidor** na tela de entrada.

## Atendimento e limites

- **Fila:** o filtro de não lidas considera apenas a página atual, não a caixa inteira.
- **Mensagens:** use **Resposta** para falar com o cliente e **Nota privada** para escrever à equipe. Confira o modo antes de enviar.
- **Anexos:** em **Anexar**, escolha um JPEG, PNG ou PDF. Também é possível gravar áudio. O limite é de 5 MiB por arquivo. O Active Storage precisa servir os arquivos na mesma origem do Chatwoot. O aplicativo recusa redirecionamentos para armazenamento externo.
- **Confirmação de envio incerta:** confira o histórico e a entrega antes de tentar novamente. O servidor pode ter recebido a mensagem, e o reenvio pode duplicá-la.

### Retomar uma conversa ao trocar de conta

Conclua o envio ou remova a mídia antes de trocar de conta. Ao voltar, o aplicativo tenta restaurar a busca, a fila (até cinco avanços de página), a conversa e os rascunhos de resposta e de nota privada. A posição de leitura depende do histórico carregado.

Se a mensagem citada ainda não estiver visível no histórico carregado, **o envio da resposta fica bloqueado**. Selecione **Carregar mensagens anteriores** até a mensagem original voltar ao histórico. A citação será restaurada automaticamente. Para responder sem ela, remova a citação pendente.

## Sessão e privacidade

**Fechar a janela mantém o aplicativo ativo.** Use **Sair do aplicativo** para encerrar o processo. Em um computador compartilhado, use **Sair da conta** antes de deixar a estação.

| Dado | O que acontece neste computador |
| --- | --- |
| Sessão | Marque **Manter sessão neste computador** somente em um dispositivo de confiança. A opção depende do Secret Service no Linux ou das Chaves no macOS. Sem o cofre, a sessão termina ao encerrar o aplicativo. |
| Busca, posição na fila, conversa e rascunhos | O contexto de retomada fica na memória. Sair da conta, perder a sessão ou encerrar o aplicativo apaga esse contexto. |
| Preferências e envios pendentes | Tema, filtros e preferências dos painéis podem sobreviver ao reinício. Os avisos locais de envio pendente guardam identificadores, o tipo de mensagem e a referência ao histórico, sem o texto nem o arquivo. |
| Arquivos baixados | Continuam em Downloads após sair da conta. Remova-os separadamente quando não forem mais necessários. |

Em **Alertas desta conta**, deixe **Mostrar prévia do conteúdo na tela** desmarcado se outras pessoas puderem ver suas notificações.

## Compilar e executar

Instale os [pré-requisitos nativos do Tauri 2](https://v2.tauri.app/start/prerequisites/), Rust estável com suporte à edição 2024, uma versão suportada do Node.js a partir de 22.13 e pnpm 10. No Linux, inclua WebKitGTK 4.1 e suporte a AppIndicator. No macOS, instale as ferramentas do Xcode.

Na raiz do repositório, instale as dependências e compile o executável local sem gerar um instalador:

```sh
pnpm install --frozen-lockfile
cargo fetch --locked --manifest-path src-tauri/Cargo.toml
pnpm tauri build --no-bundle
./src-tauri/target/release/chatwoot-desktop
```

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

## Relatar problemas com segurança

Para uma falha comum, abra uma issue com a revisão do cliente, o sistema operacional, a versão do Chatwoot, os passos para reproduzir com dados fictícios e os resultados esperado e observado. Remova de capturas e registros os endereços internos, nomes, contatos, mensagens, anexos, cookies, tokens e códigos de autenticação.

Se suspeitar de uma vulnerabilidade, não publique a reprodução em uma issue. Use **Security → Report a vulnerability** no GitHub, se disponível. Se a opção não aparecer, solicite um canal privado ao mantenedor sem divulgar detalhes da falha.

## Licença

A licença do projeto ainda não foi definida. A publicação do código não concede, por si só, permissão para redistribuí-lo.
