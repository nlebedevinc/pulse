# pulse

**Validate a connection, watch it live, get a verdict.**

`pulse` answers one question: *is my connection actually fine?* It checks every
layer of the path to a host — DNS, TCP, TLS, HTTP — then probes continuously
with a live latency graph, and ends with an honest, evidence-based verdict.

```
  pulse  google.com (142.250.217.238) · icmp · 1s

           ▂▂▁▂▂▃▂▂▂▂▂▂█▂▂▁▂▂▂▂×▂▂▂▂▃▂▂▂▂▂▂▂▂
  last 23.4ms   min 18.2ms   avg 24.1ms   max 89.3ms   jitter 3.2ms   loss 2%
  router 192.168.1.1   avg 2.1ms   jitter 0.4ms   loss 0%

  ✓ dns     29ms  142.250.217.238, 2607:f8b0:4006:816::200e
  ✓ tcp     13ms  :443
  ✓ tls     47ms  TLS 1.3 · cert 62d
  ✓ http    79ms  301 · ttfb 79ms

  q quit · 34 probes · 34s
```

On exit it prints a summary you can paste straight into a bug report:

```
pulse summary — google.com (142.250.217.238)
  34 probes over 34s via icmp · 1 lost (3%)
  rtt min/avg/max 18.2ms/24.1ms/89.3ms · p95 31.2ms · jitter 3.2ms
  router 192.168.1.1 · 0 lost (0%) · avg 2.1ms · jitter 0.4ms
  verdict: degraded — intermittent packet loss, starts beyond your router (ISP or remote side)
```

## Why pulse

`ping` proves a host replies. `pulse` proves the *path* works — and tells you
which part of it doesn't.

- **It shows which layer broke.** "DNS resolved but the TLS handshake failed"
  is a different problem from "host unreachable", and it's the first thing
  worth knowing during an outage.
- **It tells you whose problem it is.** pulse pings your router alongside
  the target. Loss at the router means your Wi-Fi or LAN; a clean router
  means the trouble is upstream — your ISP or the remote side. Same symptom,
  opposite fixes.
- **It measures what actually hurts.** Jitter and p95, not just an average.
  Tail latency and variance are what wreck calls, gaming and SSH; a mean
  figure hides both.
- **It reaches a conclusion.** Every run ends in `excellent / good / degraded
  / poor` with a reason — so the result means something to someone who doesn't
  read latency graphs for a living.

|                               | `ping` | `pulse` |
|-------------------------------|:------:|:-------:|
| DNS / TCP / TLS / HTTP timing  |   —    |    ✓    |
| Live latency graph             |   —    |    ✓    |
| Jitter and percentiles         |   —    |    ✓    |
| End-of-run quality verdict     |   —    |    ✓    |

Reach for it when a call keeps dropping, when you're sizing up unfamiliar
Wi-Fi, or when you need to show an ISP the problem is real. For scripting,
flood testing, or anywhere you can't install a binary, plain `ping` remains
the better tool.

## Install

### Homebrew — macOS and Linux

```sh
brew install nlebedevinc/tap/pulse
```

Upgrade with `brew upgrade pulse`.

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

A single binary of 1.1–1.5 MB depending on platform — no runtime, no config
files, nothing to set up.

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

Routers routinely deprioritise ICMP, so `ping`-style latency can read far
worse than the traffic you actually care about. If the numbers look
implausible, compare against `--tcp`.

With no host, pulse probes `one.one.one.one`. The router comparison only
names a culprit when the target is actually degraded, and judges the router
on loss and jitter, never latency — a busy router answers pings slowly
without forwarding traffic slowly. It is skipped for targets on your own
network, when the default route has no gateway (typical of full-tunnel
VPNs), and on Linux when unprivileged ICMP is unavailable.

pulse is interactive and needs a TTY. On Linux, unprivileged ICMP sockets may
need enabling once — or just use `--tcp`:

```sh
sudo sysctl -w net.ipv4.ping_group_range="0 2147483647"
```

## Contributing

Run `make test`, `make vet` and `make build` before opening a pull request.
Please keep the tool's scope minimal — new flags should earn their place.

## Releasing

Push a `vX.Y.Z` tag. The release workflow builds every binary and package,
test-installs the packages on Ubuntu, Debian, Fedora, Rocky, Alpine and Arch,
then publishes the GitHub release and updates the Homebrew formula in
[nlebedevinc/homebrew-tap](https://github.com/nlebedevinc/homebrew-tap).
The tap push authenticates with the `HOMEBREW_TAP_TOKEN` secret — renew it
when the token expires.

## License

[MIT](LICENSE)
