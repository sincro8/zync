# ADR 0004 — Login pelo navegador com botão único (estilo Insync)

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
O Google não permite login por senha em apps de terceiros; o fluxo é OAuth 2.0. Insync e o cliente oficial usam um botão que abre o navegador do sistema. Alternativa seria um webview embutido.

## Decisão
Botão único "Entrar com o Google". O daemon gera a URL (PKCE S256, redirect loopback `127.0.0.1:<porta efêmera>`), o app abre o navegador padrão e espera o callback (timeout 5 min). A UI mostra o estado "aguardando", com "Abrir de novo", "Copiar link" e "Cancelar". Refresh token no Secret Service (KWallet), com fallback em arquivo 0600.

## Consequências
- Nenhum campo de senha no app; o usuário usa a sessão Google já logada no navegador (2FA, passkeys etc. funcionam).
- Requer um OAuth Client ID tipo Desktop criado pelo dono do projeto (`06-google-oauth.md`).
- Enquanto o app estiver em "Testing" no Google, refresh tokens expiram em 7 dias; a UI precisa do estado "Reautenticar".
