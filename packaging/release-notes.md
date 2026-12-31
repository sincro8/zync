**English** · [Português abaixo](#pt-br)

Zync is a Google Drive client for Linux. This is an **alpha** for testing: do not rely on it as the only copy of important files.

![The new Home screen](https://raw.githubusercontent.com/sincro8/zync/v0.1.0-alpha.3/docs/design/slint/screenshots/home-en-light.png)

**What's new in alpha.3**

- **Redesigned window.** The new Home screen says how syncing is going and shows how much of your Drive is actually on this computer.
- Activity, Offline, Preferences and sign-in are cleaner and use everyday language.
- The sign-in screen shows the exact box to check on Google's page.

**Install on Fedora 44 or later (x86_64):** download the `.rpm` below and run `sudo dnf install ./zync-*.rpm`. To check the download, use `sha256sum -c SHA256SUMS`.

**Before signing in**, create your own Google OAuth client: the steps are in the [README](https://github.com/sincro8/zync#google-oauth-client), along with the user guide.

Released under the GPL-3.0 or later. The Zync source code is attached to this page; the source of its dependencies, in the exact versions of `Cargo.lock`, is on [crates.io](https://crates.io) and can be downloaded with `cargo vendor --locked`.

---

<a id="pt-br"></a>

## Português

O Zync é um cliente do Google Drive para Linux. Esta é uma versão **alpha**, para testes: não confie nela como única cópia de arquivos importantes.

![A nova tela Início](https://raw.githubusercontent.com/sincro8/zync/v0.1.0-alpha.3/docs/design/slint/screenshots/home-dark.png)

**Novidades da alpha.3**

- **Janela redesenhada.** A nova tela Início diz como está a sincronização e mostra quanto do seu Drive ocupa de verdade este computador.
- Atividade, Offline, Preferências e login mais limpos, em linguagem do dia a dia.
- A tela de entrada mostra a caixa exata que precisa ser marcada na página do Google.

**Instalar no Fedora 44 ou mais novo (x86_64):** baixe o `.rpm` abaixo e rode `sudo dnf install ./zync-*.rpm`. Para conferir o download, use `sha256sum -c SHA256SUMS`.

**Antes de entrar**, crie o seu cliente OAuth do Google: o passo a passo está em [`docs/06-google-oauth.md`](https://github.com/sincro8/zync/blob/main/docs/06-google-oauth.md). O guia de uso está no [README em português](https://github.com/sincro8/zync/blob/main/README.pt-BR.md), e as mudanças no [CHANGELOG](https://github.com/sincro8/zync/blob/main/CHANGELOG.md).

Código sob a GPL-3.0 ou posterior. O código-fonte do Zync está nos anexos desta página; o das dependências, nas versões exatas do `Cargo.lock`, está no [crates.io](https://crates.io) e é baixado com `cargo vendor --locked`.
