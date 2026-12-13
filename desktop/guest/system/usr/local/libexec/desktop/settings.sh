. /etc/default/desktop

libexec=/usr/local/libexec/desktop
poll_interval_s=0.25
passwd_file=/etc/passwd
runtime_root=/run/user

read_session_account() {
	while IFS=: read -r account _ account_uid _ _ account_home _; do
		[ "$account" = "$session_user" ] || continue
		session_uid=$account_uid
		session_home=$account_home
		return 0
	done <"$passwd_file"
	return 1
}

read_session_account
session_runtime_dir=$runtime_root/$session_uid
session_log=$session_home/.xsession-errors
