<div align="center">

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/title-dark.svg">
    <img src="docs/images/title-light.svg" alt="bekernel" height="48">
  </picture>
</p>

bekernel is a Linux desktop for workshops, labs, and short-lived test environments. It runs Debian 13 with Xfce in the browser, on the client side.

</div>

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/desktop-still.webp">
    <img src="docs/images/desktop.webp" alt="Recording of the desktop in a browser tab. Xfce starts, a terminal prints the Linux and Debian versions, and Chromium opens kernel.org.">
  </picture>
</p>

<br>

### Building and running it locally

The build requires:

- x86-64 Linux
- [rustup](https://rustup.rs) and a C compiler
- `curl`, `ar`, `tar`, and `xz`
- The repository and `~/.cache/bekernel` on the same file system

1. Build the desktop image (about 740 MB):

   ```sh
   cargo xtask desktop
   ```

2. Start the backend:

   ```sh
   cargo xtask serve
   ```

3. Open <http://127.0.0.1:7317/> in Google Chrome 137 or later. Private windows are not supported.

The repository includes a compiled kernel. To build the kernel from source, run `cargo xtask kernel`. This requires Python 3, and Docker with at least 16 CPUs.

<br>

### System design

<p align="center">
  <picture>
    <source media="(max-width: 640px)" srcset="docs/images/design/system-phone.svg">
    <img src="docs/images/design/system.svg" alt="The virtual machine in a browser window on the user's computer. The Linux kernel is drawn as the main board and the emulator as its ARM CPU. The screen, keyboard, mouse, speaker, clipboard, user disk, six image disks, and network card are connected to the board. The image disks load their files from the backend, and the network card connects to the internet through the backend.">
  </picture>
</p>

- **Linux kernel:** Runs in the browser as WebAssembly and manages the Debian programs.
- **Emulator:** Implements an ARM CPU in software and runs unmodified Debian packages. It compiles frequently executed code to WebAssembly to improve performance.
- **Virtual devices:** Provide the desktop with a screen, keyboard, mouse, sound, clipboard, disks and a network card.
- **Backend:** Serves the web page and the desktop image to the browser, and connects the desktop to the internet. The backend blocks connections to private networks and to port 25 (SMTP).

Installed programs, settings, and files are saved in the browser's storage. Clearing the site data deletes them. The browser can also delete them if the computer is low on disk space.

<br>

### Running on a server

The command `cargo xtask archive` creates an archive with the backend and the desktop image in `target/archive`. To start the backend, extract the archive on the server and run `./bekernel-server`.

The backend accepts only local connections. Run a reverse proxy with HTTPS, such as nginx, on the same server and configure the following settings:

1. Forward all requests to `127.0.0.1:7317` and set the `Host` header to `127.0.0.1:7317`.
2. Allow WebSocket connections to `/wisp/`.
3. For `/wisp/`, reject requests whose `Origin` header does not match the address of the site. Then set the `Origin` header to `http://127.0.0.1:7317`.
4. Forward `Range` requests and all response headers without changes.

<br>

### Limitations

- The virtual machine has up to 4 CPUs and 4096 MiB of memory.
- Only programs for 64-bit ARM are supported.
- Large programs, such as Chromium, start slowly.
- 3D acceleration, microphone input, and incoming connections are not supported.
- The desktop can be open in only one browser tab at a time.

<br>

### Differences from unkernel

bekernel is based on [unkernel](https://github.com/pithings/unkernel) by Pooya Parsa.

- unkernel is a software development kit for the browser and Node.js. bekernel is a Debian desktop with Xfce.
- The emulator, the virtual devices, and the browser code are written in Rust. unkernel uses Zig and TypeScript.
- bekernel does not include the 3D acceleration, video decoding, camera, USB, Bluetooth, and serial port support of unkernel.

<br>

### Licences

The kernel and the emulator are licensed under the GPL. Most of the other code is licensed under the [MIT](LICENSE) licence. The file [`REUSE.toml`](REUSE.toml) specifies the licence of each file.

The WebAssembly port of Linux is based on [linux-wasm](https://github.com/joelseverin/linux-wasm) by Joel Severin. The kernel file also contains BusyBox from the Alpine Linux package `busybox-static` and `kwbox` from unkernel. The drawing uses the Overpass font, which is licensed under the [SIL Open Font License 1.1](https://openfontlicense.org).
