# Chatwoot Desktop — regras para agentes

- Uma branch, `main`. Sem worktree nem stash. Versões seguem SemVer; registre toda mudança visível em `## [Unreleased]` do `CHANGELOG.md`.
- Tags de versão (`v*`) são sempre anotadas e coordenadas pelo mantenedor com uma release pareada. Antes de enviar qualquer tag, confira `test -x .git/hooks/pre-push`. Se o hook não existir neste checkout, pare e pergunte ao mantenedor. Nunca use `--no-verify`.
- Use o pnpm fixado em `packageManager` (`package.json`). Sem ele no PATH: `npx --yes pnpm@<versão do campo>`.
- Um binário só vai para instalação ou release depois de `pnpm typecheck`, `pnpm lint`, `pnpm test`, `cargo test --locked --manifest-path src-tauri/Cargo.toml` e `cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` passarem na mesma máquina que o compilou.
- Ao anexar um pacote a uma release, anexe também `<arquivo>.sha256` (`sha256sum -- <arquivo> > <arquivo>.sha256`; no macOS, `shasum -a 256`).
- GitHub Actions está desligado; os workflows ficam no repositório. Não reative sem pedido do mantenedor.
