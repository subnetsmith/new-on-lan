# new-on-lan

[![tests](https://github.com/subnetsmith/new-on-lan/actions/workflows/ci.yml/badge.svg)](https://github.com/subnetsmith/new-on-lan/actions/workflows/ci.yml)

A desktop app that lists every device on your home network, remembers when each one was there, and marks the ones it has never seen before.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/window-dark.png">
  <img alt="The new-on-lan window with its sample devices: a list with status, name, IP address, maker, MAC address and last seen, one device marked NEW, and on the right the chosen phone with a live ping graph and a bar that shows when it was home" src="docs/window-light.png">
</picture>

(The devices in the picture are made up. The app shows them until your first scan.)

## Download

One file, nothing to install, no administrator rights:

- [Windows](https://github.com/subnetsmith/new-on-lan/releases/latest/download/new-on-lan-windows.exe)
- [Linux (x86_64)](https://github.com/subnetsmith/new-on-lan/releases/latest/download/new-on-lan-linux)
- [macOS (Apple silicon)](https://github.com/subnetsmith/new-on-lan/releases/latest/download/new-on-lan-macos)

The files are not signed, so your system will ask first:

- Windows: SmartScreen says "Windows protected your PC". Click More info, then Run anyway.
- Linux: make it runnable with `chmod +x new-on-lan-linux`, then start it.
- macOS: run `chmod +x new-on-lan-macos`, then right-click the file and choose Open.

If you have Rust, you can build it yourself instead:

```
cargo install --git https://github.com/subnetsmith/new-on-lan
```

## Use

1. The line under the buttons says which addresses a scan will ask. Press **Scan** (or F5). It takes about 10 seconds on a normal home network.
2. The first scan is your starting list. Give devices a name, so you know what is what.
3. Press **Start watching** and leave the window open, minimised if you like. It scans again every 1, 2, 5 or 15 minutes. A device it has never seen is marked **NEW**, and the taskbar button flashes.
4. Click a device for a live ping graph and a bar that shows when it was there, over 24 hours or 7 days.
5. **Activity** lists who came and who left. **Export** saves the list as CSV or JSON.

Every network gets its own history, so a laptop does not mix up home and work.

## Why it's useful

Most home routers show who is connected now, but not who was there last night. This keeps that record on your own computer, with no account, no server and no Docker. The ping graph helps with the other common question: is it the Wi-Fi, or is it that one device?

## How it works

- A device has to answer the question "who has this address?" (ARP) before anything can talk to it, even if it ignores ping. The app sends one empty packet to every address, then reads who answered in the table your system keeps anyway. That is why it needs no administrator rights and no driver.
- The first half of a MAC address belongs to a maker. The list comes from the IEEE and is built in.
- For names it asks your network's DNS server, and the device itself (mDNS and NetBIOS).
- A network is recognised by its router's MAC address, because many homes use the same 192.168.1.x addresses. If the router changes while you are watching, it stops scanning until you say so.
- The history is a plain text file: `%APPDATA%\new-on-lan` on Windows, `~/.local/share/new-on-lan` on Linux, `~/Library/Application Support/new-on-lan` on macOS. `--data FOLDER` puts it somewhere else.

## Limits

- It only scans private home ranges (10.x, 172.16-31.x, 192.168.x) that your computer is part of, at most 1022 addresses at a time. It cannot see a guest network or another VLAN.
- It only knows what happened while it was watching. In the bar, times when nobody was scanning are left empty.
- Phones make up a MAC address for each network. If a phone changes it, the app sees a new device.
- "Not here" means it did not answer. A phone in deep sleep can miss a scan, so a device only counts as having left after 10 minutes, or longer if you scan less often.
- On macOS, a device that left can still be listed for up to 20 minutes, because macOS does not say how old its answers are.
- It shows devices. It cannot block them; do that in your router.
- IPv4 only.

Only use it on networks you own or have permission to scan.
