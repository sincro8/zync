Primeira versão pública do Zync, o cliente do Google Drive para Linux. É uma versão **alpha**, para testes: não confie nela como única cópia de arquivos importantes.

**Instalar no Fedora 44 ou mais novo (x86_64):** baixe o `.rpm` abaixo e rode `sudo dnf install ./zync-*.rpm`. Para conferir o download, use `sha256sum -c SHA256SUMS`.

**Antes de entrar**, crie o seu cliente OAuth do Google: o passo a passo está em [`docs/06-google-oauth.md`](https://github.com/sincro8/zync/blob/main/docs/06-google-oauth.md). O guia de uso está no [README](https://github.com/sincro8/zync#readme), e as mudanças no [CHANGELOG](https://github.com/sincro8/zync/blob/main/CHANGELOG.md).

Código sob a GPL-3.0 ou posterior. O código-fonte do Zync está nos anexos desta página; o das dependências, nas versões exatas do `Cargo.lock`, está no [crates.io](https://crates.io) e é baixado com `cargo vendor --locked`.
