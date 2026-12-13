export DEBIAN_FRONTEND=noninteractive

snapshot_root=http://snapshot.debian.org/archive
sources_file=/etc/apt/sources.list.d/debian.sources
sources_original=/run/debian.sources.original
lists_dir=/var/lib/apt/lists
mirror_prefix=deb.debian.org
snapshot_prefix=snapshot.debian.org_archive

pin_apt_to_snapshot() {
	cp "$sources_file" "$sources_original"
	sed -i \
		-e "s|^URIs: http://$mirror_prefix/debian-security\$|URIs: $snapshot_root/debian-security/$2|" \
		-e "s|^URIs: http://$mirror_prefix/debian\$|URIs: $snapshot_root/debian/$1|" \
		-e '/^Components:/a Check-Valid-Until: no' \
		"$sources_file"
}

rename_lists_to_mirror() {
	for list in "$lists_dir/${snapshot_prefix}_$1_$2"_*; do
		mv "$list" "$lists_dir/$(basename "$list" | sed "s|^${snapshot_prefix}_$1_$2_|${mirror_prefix}_$1_|")"
	done
}

restore_apt_sources() {
	mv "$sources_original" "$sources_file"
	rename_lists_to_mirror debian "$1"
	rename_lists_to_mirror debian-security "$2"
}

remove_build_state() {
	apt-get clean
	rm -rf /tmp/* /var/tmp/* /var/cache/debconf/*-old /var/lib/dpkg/*-old /var/lib/apt/lists/partial/*
	rm -f /var/lib/dbus/machine-id /etc/machine-id /root/.bash_history
	find /var/log -type f -exec truncate --size=0 {} +
}

install_with_apt() {
	pin_apt_to_snapshot "$1" "$2"
	apt-get update
	shift 2
	apt-get install --yes --no-install-recommends "$@"
}
