import hashlib
import os
import stat
import sys

HEADER_MAGIC = "070701"
HEADER_BYTES = 110
ALIGNMENT = 4
TRAILER = "TRAILER!!!"
SYMLINK_MODE = 0o777
EXECUTABLE_FILE_MODE = 0o755
PLAIN_FILE_MODE = 0o644
TREE_DIRECTORY_MODE = 0o755
DIRECTORY_LINKS = 2
DEVICE_NODES = (
    ("dev/console", stat.S_IFCHR, 5, 1, 0o600),
    ("dev/null", stat.S_IFCHR, 1, 3, 0o666),
)
DEVICE_NUMBER_BITS = 8
DEVICE_MAJOR_MASK = 0xFFF
DEVICE_MINOR_MASK = 0xFF
TREE_DIRECTORY = "tree"
DIRECTORIES_FILE = "directories"
APPLETS_FILE = "busybox-applets"
BUSYBOX_DIRECTORY = "bin"
BUSYBOX_NAME = "busybox"
BASE_ID_FILE = "kw/layer/usr/lib/kw-base"
BASE_ID_PREFIX = "base-"
BASE_ID_LENGTH = 16
OCTAL = 8
ARGUMENT_COUNT = 2
USAGE = "usage: pack.py RECIPE_DIRECTORY OUTPUT"
FILE = "file"
LINK = "link"
DIRECTORY = "directory"


class Tree:
    def __init__(self):
        self.entries = {}

    def add(self, path, kind, mode, content=b""):
        self.entries[path] = (kind, mode, content)

    def add_directory(self, path, mode):
        parts = path.split("/")
        for depth in range(1, len(parts)):
            parent = "/".join(parts[:depth])
            if parent not in self.entries:
                self.add(parent, DIRECTORY, TREE_DIRECTORY_MODE)
        self.add(path, DIRECTORY, mode)

    def children(self, directory):
        prefix = directory + "/" if directory else ""
        names = {}
        for path, (kind, _, _) in self.entries.items():
            if path.startswith(prefix) and "/" not in path[len(prefix) :]:
                names[path[len(prefix) :]] = kind
        return names


def read_tree(source, tree):
    for directory, directories, files in os.walk(source):
        relative = os.path.relpath(directory, source)
        if relative != ".":
            tree.add_directory(relative, TREE_DIRECTORY_MODE)
        for name in directories + files:
            path = os.path.normpath(os.path.join(relative, name))
            full = os.path.join(directory, name)
            if os.path.islink(full):
                tree.add(path, LINK, SYMLINK_MODE, os.readlink(full).encode())
            elif os.path.isfile(full):
                executable = os.lstat(full).st_mode & stat.S_IXUSR
                mode = EXECUTABLE_FILE_MODE if executable else PLAIN_FILE_MODE
                with open(full, "rb") as stream:
                    tree.add(path, FILE, mode, stream.read())


def read_lines(path):
    with open(path) as stream:
        return [line.split() for line in stream.read().splitlines() if line.strip()]


def add_recipe(recipe, tree):
    read_tree(os.path.join(recipe, TREE_DIRECTORY), tree)
    for mode, path in read_lines(os.path.join(recipe, DIRECTORIES_FILE)):
        tree.add_directory(path, int(mode, OCTAL))
    for (applet,) in read_lines(os.path.join(recipe, APPLETS_FILE)):
        tree.add(f"{BUSYBOX_DIRECTORY}/{applet}", LINK, SYMLINK_MODE, BUSYBOX_NAME.encode())


def walk(tree, directory=""):
    names = tree.children(directory)
    if directory:
        yield directory
    leaves = sorted(name for name, kind in names.items() if kind != DIRECTORY)
    for name in leaves:
        yield f"{directory}/{name}" if directory else name
    for name in sorted(name for name, kind in names.items() if kind == DIRECTORY):
        yield from walk(tree, f"{directory}/{name}" if directory else name)


def base_id(tree):
    digest = hashlib.sha256()
    for path in walk(tree):
        kind, mode, content = tree.entries[path]
        digest.update(f"{kind} {mode:o} {path} {len(content)}\n".encode())
        digest.update(content)
    return BASE_ID_PREFIX + digest.hexdigest()[:BASE_ID_LENGTH]


class Archive:
    def __init__(self, stream):
        self.stream = stream
        self.next_inode = 0

    def padding(self, length):
        self.stream.write(b"\0" * (-length % ALIGNMENT))

    def entry(self, name, mode, data=b"", links=1, device=0):
        self.next_inode += 1
        encoded = name.encode() + b"\0"
        fields = (
            self.next_inode,
            mode,
            0,
            0,
            links,
            0,
            len(data),
            0,
            0,
            (device >> DEVICE_NUMBER_BITS) & DEVICE_MAJOR_MASK,
            device & DEVICE_MINOR_MASK,
            len(encoded),
            0,
        )
        self.stream.write((HEADER_MAGIC + "".join("%08X" % value for value in fields)).encode())
        self.stream.write(encoded)
        self.padding(HEADER_BYTES + len(encoded))
        self.stream.write(data)
        self.padding(len(data))

    def tree_entry(self, path, kind, mode, content):
        if kind == DIRECTORY:
            self.entry(path, stat.S_IFDIR | mode, links=DIRECTORY_LINKS)
        elif kind == LINK:
            self.entry(path, stat.S_IFLNK | mode, content)
        else:
            self.entry(path, stat.S_IFREG | mode, content)

    def device(self, name, kind, major, minor, mode):
        number = (major << DEVICE_NUMBER_BITS) | minor
        self.entry(name, kind | mode, device=number)


def pack(recipe, output):
    tree = Tree()
    add_recipe(recipe, tree)
    tree.add(BASE_ID_FILE, FILE, PLAIN_FILE_MODE, (base_id(tree) + "\n").encode())
    with open(output, "wb") as stream:
        archive = Archive(stream)
        for path in walk(tree):
            archive.tree_entry(path, *tree.entries[path])
        for node in DEVICE_NODES:
            archive.device(*node)
        archive.entry(TRAILER, 0)


if len(sys.argv) != ARGUMENT_COUNT + 1:
    raise SystemExit(USAGE)
pack(sys.argv[1], sys.argv[2])
