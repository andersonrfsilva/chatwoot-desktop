# Chatwoot Desktop

Cliente não oficial de atendimento para Linux e macOS. Interface própria em Vue 3, com transporte, sessão e integração nativa em Rust e Tauri 2. Alvo de compatibilidade: Chatwoot 4.20.3. Em homologação, sem instaladores de produção.

## Primeiro acesso

Informe a origem HTTPS da sua instalação, por exemplo `https://atendimento.example.org`. Confira o domínio e a porta antes de confirmar. O aplicativo reinicia com esse destino. Verifique novamente o endereço antes de entrar com sua conta de agente. Não use tokens de integração. Para mudar de servidor, conclua os envios pendentes e saia da conta primeiro.

A sessão lembrada depende do Secret Service no Linux ou das Chaves no macOS. Filtros e preferências de atendimento ficam separados por servidor, usuário e conta. A opção de não lidas filtra a página atual, não a caixa inteira. Se um envio ficar sem confirmação, confira o histórico e a entrega antes de tentar de novo: o servidor pode ter recebido a mensagem.

Use uma instalação na raiz do domínio, com certificado válido e WebSocket seguro em `/cable`. Anexos exigem Active Storage na mesma origem. Redirecionamentos para armazenamento externo são recusados. Arquivos salvos em Downloads continuam lá após sair. Não há fluxo dedicado de SSO nem canal de atualização configurado por padrão.

## Desenvolvimento

Instale [os requisitos nativos do Tauri 2](https://v2.tauri.app/start/prerequisites/), Rust estável com edição 2024, Node.js 22.13+ em versão suportada e pnpm 10. No Linux, use WebKitGTK 4.1 e suporte a AppIndicator; no macOS, as ferramentas Xcode. Na raiz de uma cópia de trabalho limpa:

```sh
pnpm install --frozen-lockfile
cargo fetch --locked --manifest-path src-tauri/Cargo.toml
pnpm typecheck
pnpm lint
pnpm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
pnpm tauri build --no-bundle
```

Abra `src-tauri/target/release/chatwoot-desktop` para testar o cliente compilado. `pnpm tauri dev` inicia o ambiente de desenvolvimento. `pnpm dev` sozinho mostra apenas a prévia web, sem autenticação nativa. Não use dados reais em testes automatizados.
