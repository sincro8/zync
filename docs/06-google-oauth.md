# 06 — Google OAuth: credencial, fluxo e armazenamento

## 1. Criar a credencial (feito pelo dono do projeto, uma vez)

1. Acesse https://console.cloud.google.com/ e crie um projeto (ex.: `zync-desktop`).
2. **APIs e serviços › Biblioteca** → ative **Google Drive API**.
3. **APIs e serviços › Tela de consentimento OAuth** → tipo **Externo**, nome "Zync", e-mail de suporte, domínio opcional. Em **Escopos**, adicione `https://www.googleapis.com/auth/drive`. Em **Usuários de teste**, adicione os e-mails que vão usar o app enquanto ele estiver em "Testing" (limite de 100).
4. **Credenciais › Criar credenciais › ID do cliente OAuth** → tipo **App para computador (Desktop app)**, nome "Zync Desktop". Anote `client_id` e `client_secret`.
5. Coloque em `~/.config/zync/config.toml`:
   ```toml
   [oauth]
   client_id = "xxxxxxxx.apps.googleusercontent.com"
   client_secret = "GOCSPX-..."
   ```
   ou exporte `ZYNC_CLIENT_ID` / `ZYNC_CLIENT_SECRET`. Nunca commite esses valores.
   Crie o arquivo com o seu usuário (sem `sudo`, senão ele fica do root e legível por todos) e copie só as três linhas, sem as cercas ```` ``` ```` do Markdown. O `zync login` regrava o arquivo com permissão 0600.

Notas:
- Enquanto o app estiver em **Testing** (Testando), só os usuários de teste entram e os refresh tokens **expiram em 7 dias**. Para uso diário, publique o app em **Google Auth Platform › Público-alvo › Publicar app** (https://console.cloud.google.com/auth/audience), até o status virar **Em produção**:
  - se o botão estiver apagado, complete a página **Branding**: nome, e-mail de suporte, página inicial, política de privacidade, domínio autorizado (sem `https://`) e contato do desenvolvedor. Cuidado com espaços colados antes dos links ("não pode conter espaços em branco"). Deixe o logotipo vazio, que pode exigir verificação;
  - para uso pessoal, não é preciso enviar para verificação: ignore a Central de verificação e a faixa "Seu aplicativo precisa ser verificado". O aviso "O Google não verificou este app" continua no login (**Avançado › Acessar**), com limite de 100 usuários na vida do projeto;
  - depois de publicar, reautentique cada conta: o login feito em Testing continua com o prazo de 7 dias.
- Em apps Desktop, o `client_secret` não é segredo de verdade (a RFC 8252 assume que apps instalados não guardam segredos), mas o endpoint de token do Google exige enviá-lo. Trate-o como configuração, não como senha.

## 2. Fluxo no Zync (estilo Insync)

```
usuário clica "Entrar com o Google"
  → zyncd: AuthFlow::start()
      gera code_verifier/code_challenge (PKCE S256) e state aleatório
      TcpListener em 127.0.0.1:0 (porta efêmera P)
      monta URL de autorização:
        https://accounts.google.com/o/oauth2/v2/auth
          ?client_id=…&redirect_uri=http://127.0.0.1:P/callback
          &response_type=code&scope=https://www.googleapis.com/auth/drive%20openid%20email
          &code_challenge=…&code_challenge_method=S256&state=…
          &access_type=offline&prompt=consent
      devolve a URL
  → app abre o navegador (open::that) e mostra a tela "waiting" (timeout 5 min)
  → usuário loga e autoriza no navegador
  → Google redireciona para http://127.0.0.1:P/callback?code=…&state=…
  → listener valida state, responde HTML "Pronto, pode fechar esta aba." e fecha
  → zyncd troca code por tokens em https://oauth2.googleapis.com/token (com code_verifier)
  → about.get → e-mail, nome, cota
  → TokenStore::save(email, refresh_token, access_token, expiry)
  → sinal AccountAdded(email) → app vai para o onboarding
```

Detalhes:
- `access_type=offline` + `prompt=consent` garantem refresh token em toda autorização (sem `prompt=consent`, o Google só devolve refresh token na primeira vez).
- `scope` inclui `openid email` para obter o e-mail do `id_token` sem chamada extra; ainda assim o `about.get` é chamado para a cota.
- O listener aceita uma única conexão, só em `127.0.0.1`, com timeout; qualquer `state` diferente é rejeitado com 400.
- Erro do usuário (`error=access_denied`) vira o estado `error` na UI.
- A tela de consentimento do Google é granular: o usuário pode desmarcar a caixa do Drive ("Ver, editar, criar e excluir todos os seus arquivos do Google Drive") e mesmo assim concluir. A resposta do `/token` traz em `scope` o que foi concedido; sem `https://www.googleapis.com/auth/drive`, o Zync recusa o login (`AuthError::ScopeNotGranted`), não grava nada e pede para entrar de novo marcando a caixa. Sem essa checagem, o erro só apareceria depois, como 403 `insufficientPermissions` da Drive API.
- Para "Copiar link": a mesma URL de autorização; o callback funciona em qualquer navegador da mesma máquina.

Crate: `oauth2 = "5"` com `reqwest` como cliente HTTP (`oauth2::reqwest`), `PkceCodeChallenge::new_random_sha256()`, `CsrfToken::new_random()`, `RedirectUrl` dinâmica.

## 2.1. `zync login` (M1)

- `zync login` abre o navegador e imprime o link (para copiar, se o navegador não abrir); `zync login --no-browser` só imprime. Espera até 5 min; Ctrl+C cancela.
- Ao concluir: guarda os tokens (cofre do sistema ou arquivo 0600), chama `about.get` e mostra nome, e-mail e cota; se a conta é nova, acrescenta `[[accounts]]` ao `config.toml` com o ponto de montagem padrão `~/Google Drive/<email>`.
- A gravação reescreve o `config.toml` inteiro (comentários se perdem), sempre com permissão 0600. Credenciais vindas de `ZYNC_CLIENT_ID`/`ZYNC_CLIENT_SECRET` não são gravadas no arquivo.
- Mensagens e a página "pode fechar esta aba" saem no idioma de `language` (ou do sistema).

## 3. Armazenamento de tokens

- Preferência: **Secret Service** via `keyring = "4"` (backend padrão `zbus-secret-service`). No KDE Plasma 6, o KWallet expõe `org.freedesktop.secrets`. Entrada: service `zync`, user `<email>`, segredo = JSON `{refresh_token, access_token, expires_at}`.
- Fallback: `~/.config/zync/tokens/<email>.json` com permissão `0600`, usado quando o Secret Service não responde (sessão sem cofre, SSH). O daemon registra `warn` e a UI mostra um aviso em Contas.
- Refresh: `AuthProvider::token()` renova quando faltam < 60 s para expirar, com `Mutex` para evitar renovações simultâneas. Em `invalid_grant` (token revogado, expirado após 7 dias em Testing, senha alterada), a conta entra em `needs_reauth` e a UI mostra "Reautenticar".
- Logout/remover conta: apaga a entrada do cofre e depois pede a revogação em `https://oauth2.googleapis.com/revoke` (`POST`, `token=<refresh_token>`), uma tentativa de até 5 s, no melhor esforço: sem rede, a conta sai do mesmo jeito e o log avisa. A revogação vale para o cliente OAuth e a conta, então outros computadores com o mesmo par precisam entrar de novo.

## 4. Testes

- Unitários do `AuthFlow` com `wiremock` simulando `/token` (sucesso, `invalid_grant`, 500 com retry).
- Teste do listener: requisição com `state` errado → 400; correta → 200 e canal recebe o `code`.
- Teste manual: `zync login` com a conta real; conferir no KWalletManager a entrada `zync`.
