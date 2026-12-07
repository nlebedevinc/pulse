# pulse

**Is your connection fine? If not, is it your Wi-Fi or your ISP?**

`pulse` checks every layer of the path to a host — DNS, TCP, TLS, HTTP — then
probes it live alongside your own router, and ends with a verdict that says
what's wrong and where it starts.

```
  pulse  one.one.one.one (1.1.1.1) · icmp · 1s

           ▂▂▁▂▂▃▂▂▂▂▂▂█▂▂▁▂▂▂▂×▂▂▂▂▃▂▂▂▂▂▂▂▂
  last 23.4ms   min 18.2ms   avg 24.1ms   max 89.3ms   jitter 3.2ms   loss 3%
  router 192.168.1.1   avg 2.1ms   jitter 0.4ms   loss 0%

  ✓ dns     29ms  1.1.1.1, 1.0.0.1
  ✓ tcp     13ms  :443
  ✓ tls     47ms  TLS 1.3 · cert 62d
  ✓ http    79ms  301 · ttfb 79ms

  q quit · 34 probes · 34s
```

On exit it prints a summary you can paste straight into a bug report — or an
ISP support chat:

```
pulse summary — one.one.one.one (1.1.1.1)
  34 probes over 34s via icmp · 1 lost (3%)
  rtt min/avg/max 18.2ms/24.1ms/89.3ms · p95 31.2ms · jitter 3.2ms
  router 192.168.1.1 · 0 lost (0%) · avg 2.1ms · jitter 0.4ms
  verdict: degraded — intermittent packet loss, starts beyond your router (ISP or remote side)
```

Just run `pulse` — no host needed.

## Why pulse

`ping` proves a host replies. `pulse` proves the *path* works — and tells you
which part of it doesn't.

- **It tells you whose problem it is.** Your router is the one hop whose
  replies can be trusted, so pulse probes it alongside the target. Loss at the
  router means your Wi-Fi or LAN; a clean router means the trouble is
  upstream. Same symptom, opposite fixes — move closer to the access point, or
  call your ISP.
- **It shows which layer broke.** "DNS resolved but the TLS handshake failed"
  is a different problem from "host unreachable", and it's the first thing
  worth knowing during an outage.
- **It measures what actually hurts.** Jitter and p95, not just an average.
  Tail latency and variance are what wreck calls, gaming and SSH; a mean
  figure hides both.
- **It reaches a conclusion — an honest one.** Every run ends in `excellent /
  good / degraded / poor` with a reason. pulse only blames a side when the
  evidence supports it, and says so when it can't tell.
- **It's tiny.** One 1.1–1.5 MB binary, no runtime, no config, no root.

|                                      | `ping` | `mtr`             | `pulse` |
|--------------------------------------|:------:|:-----------------:|:-------:|
| Your Wi-Fi or your ISP?              |   —    | read it from hops |    ✓    |
| DNS / TCP / TLS / HTTP checks        |   —    |        —          |    ✓    |
| Jitter and p95                       |   —    |      stdev        |    ✓    |
| A verdict at the end                 |   —    |        —          |    ✓    |

Reach for it when a call keeps dropping, when you're sizing up unfamiliar
Wi-Fi, or when you need to show an ISP the problem is real. For scripting,
flood testing, or per-hop analysis of a long path, `ping` and `mtr` remain the
better tools.

## Install

### Homebrew — macOS and Linux

```sh
brew install nlebedevinc/tap/pulse
```

Upgrade with `brew upgrade pulse`.

### Arch Linux — AUR

```sh
yay -S pulse-cli-bin     # or paru, or any AUR helper
```

### Linux packages

Grab the package for your distro from the latest release:

```sh
url=https://github.com/nlebedevinc/pulse/releases/latest/download
arch=$(uname -m)   # x86_64 or aarch64

# Debian, Ubuntu
curl -LO $url/pulse-$arch.deb && sudo apt install ./pulse-$arch.deb
# Fedora, RHEL, Rocky
sudo dnf install $url/pulse-$arch.rpm
# Alpine
curl -LO $url/pulse-$arch.apk && sudo apk add --allow-untrusted ./pulse-$arch.apk
# Arch
curl -LO $url/pulse-$arch.pkg.tar.zst && sudo pacman -U ./pulse-$arch.pkg.tar.zst
```

These are standalone packages, not a package repository: `apt install pulse`
by name won't find it, and `apt upgrade` won't update it. To upgrade, install
the newer package the same way — or use Homebrew, which tracks releases.

### Binaries

The [releases page](https://github.com/nlebedevinc/pulse/releases) has plain
binaries for macOS (Apple Silicon, Intel) and Linux (x86_64, aarch64). The
Linux builds run on any distro with glibc 2.17 or newer — RHEL 7 onwards; the
`linux-musl` builds are fully static. Every file has a `.sha256` next to it.

### From source

```sh
cargo install --git https://github.com/nlebedevinc/pulse
```

## Usage

```sh
pulse                       # is my internet ok — and is it my wi-fi?
pulse google.com            # icmp probes, checks against :443
pulse -c 60 1.1.1.1         # stop automatically after 60 probes
pulse -i 200ms 10.0.0.1     # probe 5× per second
pulse --tcp -p 22 my-server # probe a tcp port instead of icmp
```

Quit with `q`, `esc` or `ctrl+c` — the summary prints either way. Run
`pulse --help` for the full flag list.

## Notes

Loss and jitter dominate the verdict because they hurt interactive traffic
more than raw latency does. TLS and HTTP checks run only when the port is 443.

Hosts and routers routinely block or deprioritise ICMP, so ping alone can
condemn a path that carries real traffic fine. pulse cross-checks: while it
pings, it also times a TCP connect to the same host about once a second. If
ping looks bad but TCP is clean, the verdict is graded on TCP and says so —
"this host doesn't answer ping" or "ping is deprioritised on this path" —
instead of blaming anyone. It only overrules ping when TCP has run long enough
that real loss at ping's rate would almost certainly have shown up (a lost
SYN surfaces as a ~1 s connect, and counts as loss), and never while the
router itself is dropping packets.

### How the router comparison decides

- It only names a side when the target grades `degraded` or `poor`, and only
  after at least 5 router probes.
- The router is judged on loss and jitter, never latency: a busy router
  answers pings slowly without forwarding traffic slowly.
- A router that never answers ping is reported as exactly that — pulse won't
  guess.
- If the TCP cross-check shows ping itself is misleading, nobody is blamed.
- It's skipped for targets on your own network (the router isn't on that
  path), when the default route has no gateway (typical of full-tunnel VPNs),
  and on Linux when unprivileged ICMP is unavailable.

With no host, pulse probes `one.one.one.one` — a hostname rather than
`1.1.1.1`, so the DNS check still means something.

pulse is interactive and needs a TTY. On Linux, unprivileged ICMP sockets may
need enabling once — or just use `--tcp`:

```sh
sudo sysctl -w net.ipv4.ping_group_range="0 2147483647"
```

## Contributing

Run `make test`, `make vet` and `make build` before opening a pull request.

pulse's advantages are easy to erode one reasonable change at a time, so a few
rules protect them:

- **Size is budgeted.** CI fails if the release binary outgrows its
  per-platform budget in `.github/workflows/ci.yml`. If a change needs more
  room, raise the budget in the same pull request and say what the bytes buy.
- **Dependencies are measured, not assumed.** Before adding a crate, compare
  `wc -c target/release/pulse` with and without it. Talking to the OS directly
  through `libc` is usually a few hundred bytes; a crate or a subprocess is
  often tens of kilobytes.
- **Verdicts stay honest.** pulse never blames a side, or reports loss, on
  evidence that can't support it — that's why there's no UDP probing (most
  services don't answer, which would read as 100% loss) and no per-hop
  blame beyond your own router.
- **Scope stays small.** New flags should earn their place; pulse answers
  one question well.

## Releasing

Push a `vX.Y.Z` tag. The release workflow builds every binary and package,
test-installs the packages on Ubuntu, Debian, Fedora, Rocky, Alpine and Arch,
then publishes the GitHub release, the AUR package and the Homebrew formula in
[nlebedevinc/homebrew-tap](https://github.com/nlebedevinc/homebrew-tap).
The AUR push authenticates with the `AUR_SSH_KEY` secret and the tap push
with `HOMEBREW_TAP_TOKEN` — renew the token when it expires.

## License

[MIT](LICENSE)
