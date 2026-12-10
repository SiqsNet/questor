//! Brak udostępnienia SSH oznacza propozycję tekstową, a nie nowe połączenie klienta.
use crate::store::AppState;
use serde_json::Value;

pub const INSTRUCTIONS: &str = "Jeżeli sesja SSH nie jest udostępniona tej rozmowie, nie próbuj łączyć się z serwerem przez ssh, scp, sftp, plink ani lokalną powłokę. Pokaż wyłącznie proponowane polecenie w bloku kodu Markdown z językiem, aby użytkownik mógł je skopiować. Zasugeruj Terminal → Udostępnij agentowi. Samo otwarcie terminala lub zapisanie profilu nie udziela dostępu. Po udostępnieniu korzystaj z istniejącej sesji przez narzędzie terminala, zamiast otwierać własne połączenie.";

pub fn has_remote(state: &AppState, conv: &str) -> bool {
    state.ssh_terminal.shared_kind(conv).is_some_and(|kind| !kind.local)
}
pub fn ssh_client(script: &str) -> bool {
    script.split(|c:char|c.is_whitespace() || "\"';&|(){}[]`".contains(c)).any(|token| {
        let name=token.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
        matches!(name.as_str(),"ssh"|"ssh.exe"|"scp"|"scp.exe"|"sftp"|"sftp.exe"|"plink"|"plink.exe"|"pscp"|"pscp.exe"|"psftp"|"psftp.exe")
    })
}
pub fn requires_suggestion(state: &AppState, conv: &str, script: &str) -> bool {
    !has_remote(state,conv) && ssh_client(script)
}
pub fn command(input: &Value) -> String {
    input["command"].as_str().map(str::to_string).unwrap_or_else(||input["command"].as_array()
        .map(|a|a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default())
}
pub fn blocked_tool(state: &AppState, conv: &str, tool: &str, input: &Value) -> bool {
    let command=command(input);
    (tool.ends_with("ssh_run") && !has_remote(state,conv))
        || (tool.ends_with("terminal_run") && state.ssh_terminal.grant(conv).is_none())
        || requires_suggestion(state,conv,&command)
}
pub fn suggestion(command: &str, language: &str) -> String {
    let fence="`".repeat(command.split(|c|c!='`').map(str::len).max().unwrap_or(0).max(2)+1);
    format!("Sesja SSH nie jest udostępniona agentowi. Nie uruchomiono polecenia. Propozycja do skopiowania:\n\n{fence}{language}\n{}\n{fence}\n\nAby agent wykonał polecenie, otwórz Terminal i kliknij **Udostępnij agentowi**.",crate::store::redact(command))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn recognizes_clients_in_shell_commands_and_does_not_match_hostnames_or_substrings() {
        for script in ["ssh user@host uptime", "& 'C:\\Windows\\System32\\OpenSSH\\ssh.exe' host", "bash -lc \"ssh host\"", "scp file host:/tmp", "plink.exe host", "pwd; ssh host"] {assert!(ssh_client(script),"{script}");}
        for script in ["hostname", "Get-Service sshd", "cat ~/.ssh/config", "sshd -T"] {assert!(!ssh_client(script),"{script}");}
        let text=suggestion("ssh host 'echo ```'","bash");assert!(text.contains("````bash"));
    }
}
