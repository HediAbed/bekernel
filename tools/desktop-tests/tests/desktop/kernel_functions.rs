use vm_host::Guest;

use crate::support::environment::Environment;
use crate::support::failure::{Outcome, ensure};
use crate::support::machine::{boot_without_display, create_data_disk, shell};
use crate::support::suite::run_suite;

const SINGLE_CPU: u32 = 1;
const CPU_COUNTS: [u32; 2] = [SINGLE_CPU, 2];
const USER_DISK_FILE_SYSTEM: &str = "ext2/ext3";

const VIRTUAL_NETWORK: &str = "
set -e
ip link add kwbridge type bridge
ip link add kwport type veth peer name kwpeer
ip link set kwport master kwbridge
ip link add kwdummy type dummy
ip rule add from 192.0.2.1 table 52
ip rule del from 192.0.2.1 table 52
ip link del kwport
ip link del kwbridge
ip link del kwdummy
test -e /proc/net/nf_conntrack
test -e /proc/sys/net/bridge/bridge-nf-call-iptables
";

const VPN_DEVICE: &str = "
set -e
test -c /dev/net/tun
ip tuntap add kwtunnel mode tun
ip link del kwtunnel
";

const DISK_IMAGE_SUPPORT: &str = "
set -e
for name in squashfs vfat msdos exfat iso9660 fuse autofs; do
	grep -qw \"$name\" /proc/filesystems || { echo \"$name is missing\" >&2; exit 1; }
done
test -c /dev/fuse
test \"$(readlink /etc/mtab)\" = ../proc/self/mounts
image=$(mktemp)
truncate -s 1M \"$image\"
device=$(losetup --find --show \"$image\")
losetup --detach \"$device\"
rm \"$image\"
";

const CONTAINER_LIMITS: &str = "
set -e
for name in cpu memory pids; do
	grep -qw \"$name\" /sys/fs/cgroup/cgroup.controllers || { echo \"$name is missing\" >&2; exit 1; }
done
directory=$(mktemp -d)
for name in cpu memory pids; do
	if mount -t cgroup -o \"$name\" none \"$directory\" 2>/dev/null; then
		umount \"$directory\"
		echo \"cgroup v1 can take the $name controller\" >&2
		exit 1
	fi
done
rmdir \"$directory\"
group=/sys/fs/cgroup/kwlimits
echo '+cpu +memory' > /sys/fs/cgroup/cgroup.subtree_control
mkdir \"$group\"
echo '150000 100000' > \"$group/cpu.max\"
echo 67108864 > \"$group/memory.max\"
test \"$(cat \"$group/cpu.max\" \"$group/memory.max\" | tr '\\n' ' ')\" = '150000 100000 67108864 '
rmdir \"$group\"
";

const CHILD_IN_CPU_GROUP: &str = "
set -e
group=/sys/fs/cgroup/kwcpus
echo '+cpuset' > /sys/fs/cgroup/cgroup.subtree_control
mkdir \"$group\"
(
	echo 0 > \"$group/cgroup.procs\"
	sleep 0.1
	nproc
)
rmdir \"$group\"
";

const DOCKER_STORAGE: &str = r#"
set -e
storage=$(sed -n 's/.*"data-root": *"\([^"]*\)".*/\1/p' /etc/docker/daemon.json)
test -n "$storage"
mkdir -p "$storage"
stat --file-system --format %T "$storage"
"#;

const IPTABLES_EXTENSIONS: &str = r#"
my ($NETLINK, $RAW, $NETFILTER) = (16, 3, 12);
my ($GET_GENERATION, $NEW_GENERATION, $GET_EXTENSION) = (0x0A10, 0x0A0F, 0x0B00);
my ($IPV4, $MATCH, $TARGET) = (2, 0, 1);
socket(my $socket, $NETLINK, $RAW, $NETFILTER) or die "netfilter netlink: $!\n";
sub answer {
	my ($type, $body) = @_;
	send($socket, pack("LSSLL", 16 + length($body), $type, 1, 1, 0) . $body, 0) or die "send: $!\n";
	defined(recv($socket, my $reply, 8192, 0)) or die "receive: $!\n";
	return unpack("x4S", $reply);
}
sub attribute {
	my ($type, $value) = @_;
	my $bytes = pack("SS", 4 + length($value), $type) . $value;
	return $bytes . "\0" x (-length($bytes) & 3);
}
answer($GET_GENERATION, pack("CCn", 0, 0, 0)) == $NEW_GENERATION or die "nf_tables is missing\n";
my @extensions = (
	["MASQUERADE", 0, $TARGET], ["DNAT", 2, $TARGET], ["REJECT", 0, $TARGET],
	["addrtype", 1, $MATCH], ["conntrack", 3, $MATCH], ["comment", 0, $MATCH],
	["mark", 1, $MATCH], ["statistic", 0, $MATCH],
);
for my $extension (@extensions) {
	my ($name, $revision, $kind) = @$extension;
	my $body = pack("CCn", $IPV4, 0, 0) . attribute(1, "$name\0")
		. attribute(2, pack("N", $revision)) . attribute(3, pack("N", $kind));
	answer($GET_EXTENSION, $body) == $GET_EXTENSION or die "the iptables extension $name is missing\n";
}
"#;

const DEVICE_FILTER: &str = r#"
my ($BPF, $LOAD, $ATTACH, $DEVICE_PROGRAM, $DEVICE_HOOK) = (280, 5, 8, 15, 6);
my ($READ_WORD, $SET, $JUMP_IF_NOT_EQUAL, $EXIT) = (0x61, 0xb7, 0x55, 0x95);
my ($MINOR_FROM_CONTEXT, $MINOR_OFFSET, $MINOR_OF_NULL) = (0x12, 8, 3);
my @deny_null = (
	pack("CCsl", $READ_WORD, $MINOR_FROM_CONTEXT, $MINOR_OFFSET, 0),
	pack("CCsl", $SET, 0, 0, 1),
	pack("CCsl", $JUMP_IF_NOT_EQUAL, 2, 1, $MINOR_OF_NULL),
	pack("CCsl", $SET, 0, 0, 0),
	pack("CCsl", $EXIT, 0, 0, 0),
);
my $instructions = join("", @deny_null);
my $licence = "GPL\0";
my $address = sub { unpack("Q", pack("P", $_[0])) };
sub bpf {
	my ($command, $attributes) = @_;
	my $padded = $attributes . "\0" x 96;
	my $result = syscall($BPF, $command, $padded, length($padded));
	$result >= 0 or die "bpf command $command: $!\n";
	return $result;
}
my $group = "/sys/fs/cgroup/kwdevices";
mkdir($group) or die "create the group: $!\n";
sysopen(my $directory, $group, 0) or die "open the group: $!\n";
my $program = bpf($LOAD, pack("LLQQ", $DEVICE_PROGRAM, scalar(@deny_null), $address->($instructions), $address->($licence)));
bpf($ATTACH, pack("LLLL", fileno($directory), $program, $DEVICE_HOOK, 0));
my $child = fork() // die "fork: $!\n";
if ($child == 0) {
	open(my $members, ">", "$group/cgroup.procs") or die "join the group: $!\n";
	print $members "0";
	close($members) or die "join the group: $!\n";
	open(my $zero, "<", "/dev/zero") or die "the filter denies /dev/zero: $!\n";
	open(my $null, "<", "/dev/null") and die "the filter allows /dev/null\n";
	exit 0;
}
waitpid($child, 0);
my $failed = $?;
rmdir($group) or die "remove the group: $!\n";
exit($failed ? 1 : 0);
"#;

fn perl(guest: &Guest, script: &str) -> Outcome<String> {
    shell(guest, &format!("perl - <<'PERL'\n{script}\nPERL"))
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("kernel_functions", |steps| {
        let layers = Environment::read()?.layers;
        let disks = tempfile::tempdir()?;
        for cpus in CPU_COUNTS {
            let disk = disks.path().join(format!("{cpus}.img"));
            create_data_disk(&disk)?;
            let guest = boot_without_display(&steps.stops(), &layers, Some(&disk), cpus)?;
            let on = |what: &str| format!("{what} on {cpus} CPU(s)");
            steps.step(&on("runs the kernel for this number of CPUs"), || {
                let seen = shell(&guest, "nproc")?;
                ensure(seen == cpus.to_string(), || format!("nproc prints {seen}"))
            });
            steps.step(&on("connects containers with bridges and virtual cards"), || {
                shell(&guest, VIRTUAL_NETWORK).map(drop)
            });
            steps.step(&on("loads the iptables extensions of container runtimes"), || {
                perl(&guest, IPTABLES_EXTENSIONS).map(drop)
            });
            steps.step(&on("limits the CPU time and memory of a group"), || {
                shell(&guest, CONTAINER_LIMITS).map(drop)
            });
            if cpus > SINGLE_CPU {
                steps.step(&on("gives a child in a CPU group every CPU of its parent"), || {
                    let seen = shell(&guest, CHILD_IN_CPU_GROUP)?;
                    ensure(seen == cpus.to_string(), || format!("nproc prints {seen}"))
                });
            }
            steps.step(&on("applies the device filter of a container"), || {
                perl(&guest, DEVICE_FILTER).map(drop)
            });
            steps.step(&on("keeps the files of Docker on the user disk"), || {
                let seen = shell(&guest, DOCKER_STORAGE)?;
                ensure(seen == USER_DISK_FILE_SYSTEM, || format!("the file system is {seen}"))
            });
            steps.step(&on("creates the tunnel device of a VPN"), || shell(&guest, VPN_DEVICE).map(drop));
            steps.step(&on("offers FUSE, loop devices and the file systems of disk images"), || {
                shell(&guest, DISK_IMAGE_SUPPORT).map(drop)
            });
        }
        Ok(())
    })
}
