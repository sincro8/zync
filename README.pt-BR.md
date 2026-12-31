<p align="center"><a href="README.md">English</a> · <strong>🇧🇷 Português (PT-BR)</strong></p>

<p align="center">
  <img src="packaging/icons/hicolor/scalable/apps/zync.svg" width="96" alt="">
</p>

<h1 align="center">Zync</h1>

<p align="center">
  <strong>Seu Google Drive como uma pasta no Linux.</strong><br>
  Os arquivos aparecem na hora e só ocupam espaço quando você abre.
</p>

<p align="center">
  <a href="https://github.com/sincro8/zync/releases"><img src="https://img.shields.io/github/v/release/sincro8/zync?include_prereleases&label=vers%C3%A3o" alt="Versão"></a>
  <a href="https://github.com/sincro8/zync/actions/workflows/ci.yml"><img src="https://github.com/sincro8/zync/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0--or--later-blue" alt="Licença GPL-3.0 ou posterior"></a>
</p>

<p align="center">
  <a href="#instalação">Instalar</a> ·
  <a href="#cliente-oauth-do-google">Configurar</a> ·
  <a href="#como-usar">Usar</a> ·
  <a href="#problemas">Problemas</a> ·
  <a href="#desenvolvimento">Desenvolver</a>
</p>

![Janela do Zync com duas contas](docs/design/slint/screenshots/home-dark.png)

> [!WARNING]
> O Zync está em **alpha**. Ele escreve no seu Drive de verdade: comece com uma conta de teste ou tenha outra cópia dos arquivos importantes.

**O Zync é uma alternativa de código aberto ao Insync** para quem usa o Google Drive no Linux: gratuito, com cache local inteligente e com código que qualquer pessoa pode conferir e melhorar.

## O que ele faz

- **Arquivos sob demanda:** o Drive inteiro aparece em `~/Google Drive/<sua conta>`, e o conteúdo só baixa quando você abre.
- **Cache local inteligente:** só as partes lidas são baixadas, e elas ficam no disco para abrir rápido na próxima vez, até sem rede. Você define o limite de espaço, e o Zync libera o que for preciso sozinho.
- **Edição direta:** salve em qualquer programa, e o arquivo sobe sozinho. Sem rede, a alteração espera na fila.
- **Pastas offline:** as que você marcar ficam inteiras no disco.
- **Várias contas**, com Meu Drive, drives compartilhados e itens compartilhados com você (estes, somente leitura).
- **Google Docs:** abrem no navegador ou aparecem como arquivos do Office, somente leitura.
- **Feito para o desktop:** ícone na bandeja, janela de preferências, notificações e linha de comando.

| Atividade | Pastas offline |
|---|---|
| ![Tela Atividade](docs/design/slint/screenshots/activity-dark.png) | ![Tela Offline](docs/design/slint/screenshots/offline-dark.png) |

## Instalação

Você precisa de Linux com systemd e sessão gráfica, FUSE 3 (`fuse3`) e, de preferência, um cofre de senhas (KWallet ou GNOME Keyring). O Zync é desenvolvido e testado no Fedora com KDE Plasma em Wayland; em outros ambientes, ainda não foi testado.

### Fedora 44 ou mais novo (x86_64)

Baixe o `.rpm` da [página de versões](https://github.com/sincro8/zync/releases) e, na pasta do download, rode:

```bash
sudo dnf install ./zync-*.rpm
```

### Outras distribuições: a partir do código

Com o Rust 1.99 ou mais novo, um compilador C/C++, `cmake` e Python 3:

```bash
git clone https://github.com/sincro8/zync.git
cd zync
scripts/install.sh
```

O script compila e instala só para o seu usuário, em `~/.local`, sem pedir root.

## Cliente OAuth do Google

O Zync ainda não tem um cadastro próprio aprovado pelo Google, então cada pessoa cria o seu, de graça, **uma única vez**:

1. No [Google Cloud Console](https://console.cloud.google.com/), crie um projeto e ative a **Google Drive API**.
2. Configure a tela de consentimento como **Externo** e inclua o seu e-mail em **Usuários de teste**.
3. Em **Credenciais**, crie um **ID do cliente OAuth** do tipo **App para computador**.
4. Salve os dois valores em `~/.config/zync/config.toml`:

   ```toml
   [oauth]
   client_id = "....apps.googleusercontent.com"
   client_secret = "GOCSPX-..."
   ```

### Evitar o login toda semana

Enquanto o app no Google estiver em "Teste", **cada login vence em 7 dias**. Para evitar isso, publique o app. Para uso pessoal, não é preciso passar pela verificação do Google:

1. No Google Cloud Console, abra [Google Auth Platform › Público-alvo](https://console.cloud.google.com/auth/audience) e clique em **Publicar app**. O status deve mudar para **Em produção**.
2. Se o botão estiver apagado, preencha antes a página **Branding**. A página inicial, a política de privacidade e os termos podem ser links do seu próprio repositório ou site. Deixe o logotipo vazio, porque ele pode exigir a verificação.
3. Pode ignorar os avisos de que o app "precisa ser verificado".
4. No Zync, use **Início › ⋯ da conta › Reautenticar**. É preciso mesmo que a conta pareça conectada, porque o login atual foi feito no modo de teste.

Ao entrar, o Google avisa que não verificou o app. Como o app é seu, clique em **Avançado** e continue.

O passo a passo completo está em [docs/06-google-oauth.md](docs/06-google-oauth.md).

## Como usar

### Entrar pela primeira vez

1. Abra o **Zync** no menu de aplicativos.
2. Clique em **Entrar com o Google** e autorize no navegador, deixando **marcada** a permissão do Google Drive. O Zync nunca vê a sua senha.
3. Escolha a pasta e como os Google Docs devem aparecer.
4. Abra `~/Google Drive/<sua conta>` no gerenciador de arquivos.

Dentro dela, `My Drive` é o Meu Drive, `Shared drives` são os drives compartilhados e `Shared with me` é o que compartilharam com você.

### Tarefas comuns

| Quero… | Como fazer |
|---|---|
| Usar uma pasta sem internet | **Offline › Escolher pastas** e marque a pasta |
| Limitar o espaço em disco | **Preferências › Espaço para arquivos abertos** (10 GB por padrão). As pastas offline não são removidas |
| Ver o que está subindo ou baixando | **Atividade** |
| Pausar a sincronização | **Início › Pausar**, ou o menu do ícone na bandeja. A pasta continua acessível |
| Adicionar outra conta | **Início › Contas › Adicionar** |
| Abrir Docs no LibreOffice | Escolha **Exportar Office** para os Google Docs em **Preferências** |
| Recuperar algo que apaguei | Está na lixeira do Drive, a não ser que você tenha escolhido a exclusão definitiva |

**Se o mesmo arquivo mudar em dois lugares**, nada é sobrescrito: a sua versão sobe ao lado, como `nome (conflicted copy AAAA-MM-DD).ext`, e o Zync avisa.

### Linha de comando

```bash
zync login                                        # entra com uma conta
zync status                                       # estado das contas e transferências
zync pin voce@gmail.com "My Drive/Projetos"       # deixa a pasta offline
zync unpin voce@gmail.com "My Drive/Projetos"     # deixa de manter offline
zync pause voce@gmail.com                         # pausa (resume retoma)
zync cache clear voce@gmail.com                   # libera espaço; as pastas offline ficam
zync config get                                   # mostra as preferências
zync config set cache_limit_gib 20                # muda uma delas
zync logout voce@gmail.com                        # remove a conta deste computador
```

`zync --help` mostra todos os comandos.

## Problemas

| Sintoma | O que fazer |
|---|---|
| A janela mostra "O Zync está parado" | `systemctl --user restart zync`. Se continuar, veja `journalctl --user -u zync` |
| A conta pede para reautenticar | Clique em **Entrar com o Google** no Início. Se acontece toda semana, veja [Evitar o login toda semana](#evitar-o-login-toda-semana) |
| "Faltou autorizar o Google Drive" ao entrar | Entre de novo e marque a caixa do Google Drive na página do Google |
| A pasta travou depois de uma queda | `fusermount3 -u "$HOME/Google Drive/<sua conta>"` e depois `systemctl --user restart zync` |
| Um arquivo não abre sem rede | Só abrem os que já estão no cache ou em pastas offline |

Para relatar um erro, abra uma [issue](https://github.com/sincro8/zync/issues). **Preferências › Sobre › Reportar problema** gera um relatório com versões e logs. Leia-o antes de publicar: ele não inclui e-mails, mas os logs podem conter outros dados seus.

## Desinstalar

- **RPM:** `sudo dnf remove zync`.
- **Pelo código:** `scripts/uninstall.sh`. Com `--purge`, apaga também a configuração, o cache, os tokens e as alterações que ainda não subiram.

## Próximos passos

Hoje o Zync funciona só com o Google Drive. Nos planos, ainda sem data:

- **Microsoft OneDrive** como próximo provedor e, depois, outros serviços de nuvem;
- verificação do Google, para você não precisar mais criar o próprio cliente OAuth;
- listagem mais rápida de pastas com milhares de itens;
- testes em mais distribuições e ambientes gráficos.

## Desenvolvimento

O Zync é escrito em Rust: `zyncd` monta a pasta (FUSE) e sincroniza; a janela (Slint) e o comando `zync` conversam com ele por D-Bus.

```bash
cargo build --workspace
scripts/check.sh        # formatação, lint, traduções e testes
scripts/rpm.sh          # gera o RPM
```

Comece por [docs/](docs/README.md), que traz a arquitetura, as convenções e as decisões do projeto. O [AGENTS.md](AGENTS.md) reúne as regras para colaboradores e agentes de IA.

## Licença

Veja também a [Política de Privacidade](PRIVACY.md#política-de-privacidade-do-zync) e os [Termos de Serviço](TERMS.md#termos-de-serviço-do-zync).

Criado por **Thiago Braga Marins Araujo**. Copyright © 2026 Sincro8.

O Zync é software livre: você pode redistribuí-lo e modificá-lo sob os termos da GNU General Public License, versão 3 ou (a seu critério) qualquer versão posterior, publicada pela Free Software Foundation (`GPL-3.0-or-later`). Ele é distribuído na esperança de ser útil, mas **sem nenhuma garantia**. O texto completo está em [`LICENSE`](LICENSE).

A licença cobre o código, não as marcas: os nomes e logotipos Zync e Sincro8 não são licenciados por ela. Se distribuir uma versão modificada, use outro nome e outro logotipo. Google Drive é marca do Google LLC, e Insync é marca do seu titular; o Zync não é afiliado a nenhum dos dois nem endossado por eles.

Os componentes de terceiros e as suas licenças estão em `THIRD-PARTY-LICENSES.txt`, gerado por `scripts/licenses.py` e instalado junto, também acessível em Preferências › Sobre › **Licenças de terceiros**. A interface usa o [Slint](https://slint.dev) sob a GPL-3.0.
