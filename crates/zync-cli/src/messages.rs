//! CLI texts in pt-BR (source), English and Spanish (ADR 0007): the pt-BR text is the key of
//! the catalogs in `i18n/` (`zync_core::catalog`). Placeholders such as `{email}` are filled
//! by [`fill`].

use std::sync::OnceLock;

use zync_core::catalog::tr;
use zync_core::i18n::Lang;

pub struct Messages {
    pub about: &'static str,
    pub login_about: &'static str,
    pub login_no_browser: &'static str,
    pub ls_about: &'static str,
    pub ls_email: &'static str,
    pub ls_path: &'static str,
    pub opening_browser: &'static str,
    pub open_link: &'static str,
    pub browser_failed: &'static str,
    pub waiting: &'static str,
    pub scope_hint: &'static str,
    /// `{name}`, `{email}`
    pub signed_in: &'static str,
    /// `{used}`, `{total}`
    pub quota: &'static str,
    /// `{used}`
    pub quota_unlimited: &'static str,
    pub saved_keyring: &'static str,
    /// `{path}`
    pub saved_file: &'static str,
    /// `{mount}`, `{config}`
    pub account_added: &'static str,
    pub account_known: &'static str,
    pub cancelled: &'static str,
    pub empty_folder: &'static str,
    pub error: &'static str,
    /// `{field}`, `{config}`
    pub err_oauth_missing: &'static str,
    /// `{detail}`
    pub err_config: &'static str,
    /// `{detail}`, `{config}`
    pub err_rejected: &'static str,
    pub err_timeout: &'static str,
    pub err_denied: &'static str,
    pub err_scope: &'static str,
    pub err_network: &'static str,
    /// `{email}`
    pub err_not_signed_in: &'static str,
    /// `{email}`
    pub err_reauth: &'static str,
    /// `{email}`
    pub err_invalid_email: &'static str,
    /// `{path}`
    pub err_not_found: &'static str,
    /// `{path}`
    pub err_not_folder: &'static str,
    pub pin_about: &'static str,
    pub unpin_about: &'static str,
    pub cache_about: &'static str,
    pub cache_clear_about: &'static str,
    pub mount_path: &'static str,
    /// `{path}`
    pub pinned: &'static str,
    /// `{path}`
    pub already_pinned: &'static str,
    /// `{path}`
    pub unpinned: &'static str,
    pub daemon_down: &'static str,
    /// `{freed}`, `{pinned}`
    pub cache_cleared: &'static str,
    /// `{path}`
    pub err_path_not_found: &'static str,
    /// `{path}`
    pub err_not_pinned: &'static str,
    /// `{path}`, `{mount}`
    pub err_outside_mount: &'static str,
    pub logout_about: &'static str,
    pub accounts_about: &'static str,
    pub status_about: &'static str,
    pub status_json: &'static str,
    pub pause_about: &'static str,
    pub resume_about: &'static str,
    pub open_about: &'static str,
    pub open_path: &'static str,
    pub config_about: &'static str,
    pub config_get_about: &'static str,
    pub config_set_about: &'static str,
    pub config_key: &'static str,
    pub config_value: &'static str,
    pub state_idle: &'static str,
    pub state_syncing: &'static str,
    pub state_paused: &'static str,
    pub state_offline: &'static str,
    pub state_error: &'static str,
    pub state_needs_reauth: &'static str,
    pub state_stopped: &'static str,
    pub code_quota_exceeded: &'static str,
    pub code_auth_expired: &'static str,
    pub code_permission_denied: &'static str,
    pub code_upload_failed: &'static str,
    pub code_mount_failed: &'static str,
    pub uploading: &'static str,
    pub downloading: &'static str,
    /// `{direction}`, `{path}`, `{done}`, `{total}`, `{speed}`
    pub transfer_line: &'static str,
    pub daemon_not_running: &'static str,
    pub login_daemon_down: &'static str,
    /// `{email}`, `{mount}`
    pub account_ready: &'static str,
    /// `{email}`
    pub logged_out: &'static str,
    /// `{email}`
    pub err_unsynced: &'static str,
    /// `{email}`
    pub err_no_account: &'static str,
    pub err_login_in_progress: &'static str,
    /// `{email}`
    pub paused_msg: &'static str,
    /// `{email}`
    pub resumed_msg: &'static str,
    pub no_accounts: &'static str,
    /// `{path}`
    pub err_open_outside: &'static str,
    /// `{path}`
    pub err_no_link: &'static str,
    /// `{path}`
    pub err_bad_shortcut: &'static str,
    /// `{key}`, `{keys}`
    pub err_unknown_setting: &'static str,
    /// `{key}`, `{value}`
    pub setting_saved: &'static str,
}

/// The texts in `lang`, from the catalogs (built once per language).
pub fn get(lang: Lang) -> &'static Messages {
    static CELLS: [OnceLock<Messages>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let index = match lang {
        Lang::PtBr => 0,
        Lang::En => 1,
        Lang::Es => 2,
    };
    CELLS[index].get_or_init(|| build(lang))
}

fn build(lang: Lang) -> Messages {
    Messages {
        about: tr(lang, "Cliente do Google Drive para Linux"),
        login_about: tr(lang, "Entra com o Google pelo navegador e adiciona a conta"),
        login_no_browser: tr(lang, "Não abre o navegador; só mostra o link de login"),
        ls_about: tr(
            lang,
            "Lista uma pasta de My Drive direto pela API (depuração)",
        ),
        ls_email: tr(lang, "E-mail da conta"),
        ls_path: tr(lang, "Caminho dentro de My Drive (padrão: a raiz)"),
        opening_browser: tr(lang, "Abrindo o navegador para entrar com o Google…"),
        open_link: tr(lang, "Se o navegador não abrir, acesse este link:"),
        browser_failed: tr(
            lang,
            "Não foi possível abrir o navegador. Abra o link acima manualmente.",
        ),
        scope_hint: tr(
            lang,
            "Na tela do Google, marque a caixa do Google Drive (“Ver, editar, criar e excluir…”). Sem ela, o login não é concluído.",
        ),
        waiting: tr(lang, "Aguardando o navegador (até 5 min; Ctrl+C cancela)…"),
        signed_in: tr(lang, "Conectado como {name} <{email}>."),
        quota: tr(lang, "Espaço: {used} de {total} usados."),
        quota_unlimited: tr(lang, "Espaço usado: {used} (sem limite)."),
        saved_keyring: tr(
            lang,
            "Credenciais guardadas no cofre do sistema (Secret Service).",
        ),
        saved_file: tr(
            lang,
            "Cofre do sistema indisponível; credenciais guardadas em {path} (permissão 0600).",
        ),
        account_added: tr(
            lang,
            "Conta adicionada a {config}. Ponto de montagem: {mount}",
        ),
        account_known: tr(
            lang,
            "A conta já estava configurada; credenciais atualizadas.",
        ),
        cancelled: tr(lang, "Login cancelado."),
        empty_folder: tr(lang, "(pasta vazia)"),
        error: tr(lang, "Erro"),
        err_oauth_missing: tr(
            lang,
            "Falta o {field} do OAuth. Crie a credencial como em docs/06-google-oauth.md e coloque client_id e client_secret na seção [oauth] de {config}, ou exporte ZYNC_CLIENT_ID e ZYNC_CLIENT_SECRET.",
        ),
        err_config: tr(lang, "Configuração inválida: {detail}"),
        err_rejected: tr(
            lang,
            "O Google recusou o pedido ({detail}). Confira o client_id e o client_secret em {config}.",
        ),
        err_timeout: tr(
            lang,
            "O tempo para entrar acabou (5 min). Rode `zync login` de novo.",
        ),
        err_denied: tr(
            lang,
            "O login foi cancelado no navegador. Nenhuma conta foi conectada.",
        ),
        err_scope: tr(
            lang,
            "O acesso ao Google Drive não foi autorizado. Rode `zync login` de novo e, na tela do Google, marque \"Ver, editar, criar e excluir todos os seus arquivos do Google Drive\".",
        ),
        err_network: tr(
            lang,
            "Sem conexão com o Google. Verifique a rede e tente de novo.",
        ),
        err_not_signed_in: tr(
            lang,
            "A conta {email} não está conectada. Rode `zync login`.",
        ),
        err_reauth: tr(
            lang,
            "A conta {email} precisa entrar de novo. Rode `zync login`.",
        ),
        err_invalid_email: tr(lang, "E-mail inválido: {email}"),
        err_not_found: tr(lang, "Não encontrado em My Drive: {path}"),
        err_not_folder: tr(lang, "Não é uma pasta: {path}"),
        pin_about: tr(lang, "Deixa uma pasta ou arquivo disponível offline"),
        unpin_about: tr(lang, "Deixa de manter uma pasta ou arquivo offline"),
        cache_about: tr(lang, "Gerencia o cache local"),
        cache_clear_about: tr(lang, "Apaga o cache local da conta (pastas offline ficam)"),
        mount_path: tr(
            lang,
            "Caminho dentro da pasta da conta (ex.: \"My Drive/Projetos\") ou caminho absoluto dentro dela",
        ),
        pinned: tr(
            lang,
            "{path} vai ficar disponível offline. O zyncd baixa o conteúdo em segundo plano.",
        ),
        already_pinned: tr(lang, "{path} já estava disponível offline."),
        unpinned: tr(
            lang,
            "{path} não fica mais offline; o conteúdo pode sair do cache quando faltar espaço.",
        ),
        daemon_down: tr(
            lang,
            "O zyncd não está rodando; o download começa quando ele subir.",
        ),
        cache_cleared: tr(
            lang,
            "Cache limpo: {freed} liberados. Os arquivos offline foram mantidos ({pinned}).",
        ),
        err_path_not_found: tr(lang, "Não encontrado: {path}"),
        err_not_pinned: tr(lang, "{path} não estava disponível offline."),
        err_outside_mount: tr(lang, "{path} não está dentro da pasta da conta ({mount})."),
        logout_about: tr(
            lang,
            "Remove a conta deste computador (os arquivos ficam no Google Drive)",
        ),
        accounts_about: tr(lang, "Lista as contas configuradas"),
        status_about: tr(lang, "Mostra o estado de cada conta e as transferências"),
        status_json: tr(lang, "Saída em JSON (para scripts)"),
        pause_about: tr(lang, "Pausa a sincronização da conta"),
        resume_about: tr(lang, "Retoma a sincronização da conta"),
        open_about: tr(
            lang,
            "Abre no navegador um item do mount (.gdoc, .gsheet… ou qualquer arquivo ou pasta)",
        ),
        open_path: tr(lang, "Arquivo ou pasta dentro do mount"),
        config_about: tr(lang, "Mostra ou altera as preferências"),
        config_get_about: tr(lang, "Mostra as preferências (ou uma delas)"),
        config_set_about: tr(lang, "Altera uma preferência"),
        config_key: tr(lang, "Nome da preferência (ex.: cache_limit_gib)"),
        config_value: tr(lang, "Novo valor"),
        state_idle: tr(lang, "Sincronizado"),
        state_syncing: tr(lang, "Sincronizando"),
        state_paused: tr(lang, "Pausado"),
        state_offline: tr(lang, "Offline"),
        state_error: tr(lang, "Erro"),
        state_needs_reauth: tr(lang, "Reautenticar"),
        state_stopped: tr(lang, "zyncd parado"),
        code_quota_exceeded: tr(lang, "o armazenamento do Google Drive está cheio"),
        code_auth_expired: tr(
            lang,
            "o acesso expirou; rode `zync login` (se expira toda semana, veja o README)",
        ),
        code_permission_denied: tr(lang, "sem permissão para alterar um item no Drive"),
        code_upload_failed: tr(lang, "uma alteração não pôde ser enviada"),
        code_mount_failed: tr(lang, "não foi possível montar a pasta da conta"),
        uploading: tr(lang, "enviando"),
        downloading: tr(lang, "baixando"),
        transfer_line: tr(lang, "  {direction} {path}: {done} de {total} ({speed}/s)"),
        daemon_not_running: tr(
            lang,
            "O zyncd não está rodando. Inicie com `systemctl --user start zync`.",
        ),
        login_daemon_down: tr(
            lang,
            "O zyncd não está rodando: a pasta da conta aparece quando ele subir (`systemctl --user start zync`).",
        ),
        account_ready: tr(lang, "Conta {email} conectada. Pasta: {mount}"),
        logged_out: tr(
            lang,
            "Conta {email} removida deste computador. Os arquivos continuam no Google Drive.",
        ),
        err_unsynced: tr(
            lang,
            "A conta {email} ainda tem alterações sem enviar. Espere terminar (veja `zync status`) e tente de novo.",
        ),
        err_no_account: tr(lang, "A conta {email} não está configurada no Zync."),
        err_login_in_progress: tr(
            lang,
            "Já há um login esperando o navegador. Conclua-o antes de começar outro.",
        ),
        paused_msg: tr(
            lang,
            "Sincronização de {email} pausada. Os arquivos continuam acessíveis.",
        ),
        resumed_msg: tr(lang, "Sincronização de {email} retomada."),
        no_accounts: tr(lang, "Nenhuma conta configurada. Rode `zync login`."),
        err_open_outside: tr(
            lang,
            "{path} não está dentro da pasta de uma conta do Zync.",
        ),
        err_no_link: tr(
            lang,
            "{path} ainda não está no Google Drive; não há página para abrir.",
        ),
        err_bad_shortcut: tr(lang, "{path} não é um atalho válido do Google Docs."),
        err_unknown_setting: tr(lang, "Preferência desconhecida: {key}. Opções: {keys}."),
        setting_saved: tr(lang, "{key} = {value} (salvo)"),
    }
}

/// Replaces each `{key}` with its value.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |text, (key, value)| {
            text.replace(&format!("{{{key}}}"), value)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each template must carry the same placeholders in the three languages.
    #[test]
    fn placeholders_match_across_languages() {
        fn placeholders(text: &str) -> Vec<String> {
            let mut found: Vec<String> = text
                .split('{')
                .skip(1)
                .filter_map(|rest| rest.split_once('}').map(|(key, _)| key.to_owned()))
                .collect();
            found.sort();
            found
        }
        fn all(m: &Messages) -> Vec<&'static str> {
            vec![
                m.about,
                m.login_about,
                m.login_no_browser,
                m.ls_about,
                m.ls_email,
                m.ls_path,
                m.opening_browser,
                m.open_link,
                m.browser_failed,
                m.waiting,
                m.scope_hint,
                m.signed_in,
                m.quota,
                m.quota_unlimited,
                m.saved_keyring,
                m.saved_file,
                m.account_added,
                m.account_known,
                m.cancelled,
                m.empty_folder,
                m.error,
                m.err_oauth_missing,
                m.err_config,
                m.err_rejected,
                m.err_timeout,
                m.err_denied,
                m.err_scope,
                m.err_network,
                m.err_not_signed_in,
                m.err_reauth,
                m.err_invalid_email,
                m.err_not_found,
                m.err_not_folder,
                m.pin_about,
                m.unpin_about,
                m.cache_about,
                m.cache_clear_about,
                m.mount_path,
                m.pinned,
                m.already_pinned,
                m.unpinned,
                m.daemon_down,
                m.cache_cleared,
                m.err_path_not_found,
                m.err_not_pinned,
                m.err_outside_mount,
                m.logout_about,
                m.accounts_about,
                m.status_about,
                m.status_json,
                m.pause_about,
                m.resume_about,
                m.open_about,
                m.open_path,
                m.config_about,
                m.config_get_about,
                m.config_set_about,
                m.config_key,
                m.config_value,
                m.state_idle,
                m.state_syncing,
                m.state_paused,
                m.state_offline,
                m.state_error,
                m.state_needs_reauth,
                m.state_stopped,
                m.code_quota_exceeded,
                m.code_auth_expired,
                m.code_permission_denied,
                m.code_upload_failed,
                m.code_mount_failed,
                m.uploading,
                m.downloading,
                m.transfer_line,
                m.daemon_not_running,
                m.login_daemon_down,
                m.account_ready,
                m.logged_out,
                m.err_unsynced,
                m.err_no_account,
                m.err_login_in_progress,
                m.paused_msg,
                m.resumed_msg,
                m.no_accounts,
                m.err_open_outside,
                m.err_no_link,
                m.err_bad_shortcut,
                m.err_unknown_setting,
                m.setting_saved,
            ]
        }
        let source = all(get(Lang::PtBr));
        for other in [get(Lang::En), get(Lang::Es)] {
            for (pt, text) in source.iter().zip(all(other)) {
                assert!(!text.trim().is_empty());
                assert_eq!(placeholders(pt), placeholders(text), "{pt:?} vs {text:?}");
            }
        }
    }

    #[test]
    fn fills_placeholders() {
        assert_eq!(
            fill(
                get(Lang::PtBr).quota,
                &[("used", "13,9 GB"), ("total", "15 GB")]
            ),
            "Espaço: 13,9 GB de 15 GB usados."
        );
    }
}
