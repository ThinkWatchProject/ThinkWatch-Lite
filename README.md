<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.png">
    <img src="docs/brand/logo.png" alt="ThinkWatch Lite" width="560">
  </picture>
</p>

<p align="center">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri_2-24C8DB?style=for-the-badge&logo=tauri&logoColor=white" />
  <img alt="React 19" src="https://img.shields.io/badge/React_19-61DAFB?style=for-the-badge&logo=react&logoColor=black" />
  <img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-750014?style=for-the-badge" />
  <img alt="Platforms: macOS, Windows and Linux" src="https://img.shields.io/badge/Platforms-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-2F6F9F?style=for-the-badge" />
</p>

# ThinkWatch Lite

**[English](README.md) | [中文](README.zh-CN.md)**

A local gateway for Claude Code, Codex and other AI clients, on macOS, Windows
and Linux. Each client is connected once; after that, upstreams and models
change without touching its configuration. Every request is recorded with its
cost and route; the API keys in it can be replaced before it leaves the
machine, and dangerous tool calls a relay slips into an answer can be cut off
before the client runs them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/en/overview-dark.png">
  <img src="docs/screenshots/en/overview-light.png" alt="The overview for the last seven days: tokens, cost, requests, cache hits, first token and traffic, each with the change against the seven days before, over a chart of the selected one; below, where the tokens went by model and the quotas and balances the upstreams report">
</picture>

## Sponsors

<details open>
<summary>Thanks to the sponsors below for supporting the development of ThinkWatch Lite. <a href="mailto:fylorn@outlook.com?subject=ThinkWatch%20Lite%20Sponsorship">Become a sponsor</a></summary>
<br>

<table>
  <tr>
    <td width="30%"><a href="https://mozhenzhen.com/go/thinkwatch"><img src="docs/sponsors/mozhenzhen-plate.png" alt="Mozhenzhen" width="100%"></a></td>
    <td><b>Before you pay for AI, check Mozhenzhen</b><br>Is a monthly subscription worth it, or would you spend less paying by the token? Look up your model on Mozhenzhen to compare official subscriptions, API rates, and bundles. It’s free to use, with over 350,000 listings across more than 2,000 models. If an API relay is new to you, you can read user reviews and model verification reports before you try it. You can also check prices and support terms for accounts, top-ups, and team seats, or browse the daily list of free credits and deals. <a href="https://mozhenzhen.com/go/thinkwatch">mozhenzhen.com ↗</a></td>
  </tr>
  <tr>
    <td width="30%"><a href="https://www.voyageage.com"><img src="docs/sponsors/voyageage-plate.png" alt="VoyageAge" width="100%"></a></td>
    <td><b>One API. More models. Lower costs.</b><br>VoyageAge brings leading AI models together through one OpenAI-compatible API. Built for developers, teams, and AI startups, it offers competitive pricing and pay-as-you-go billing, making it easier to integrate AI into your projects. Sign up for free trial credits and start building. <a href="https://www.voyageage.com">voyageage.com ↗</a></td>
  </tr>
</table>

<sub>Sponsors are independent third parties, not endorsed by ThinkWatch. <a href="https://thinkwat.ch/sponsors#disclaimer">Disclaimer</a></sub>

</details>

## Highlights

- **Connect once, switch freely.** Claude Code, Claude Desktop, Codex,
  opencode, Pi, MiniMax Code, oh-my-pi, Grok Build, Qwen Code, Hermes Agent, Zed, Aider and
  DeepSeek Harness are pointed at the gateway in one step, with the change
  previewed, the original file backed up and a restore always available;
  Cursor, Continue and Antigravity CLI come with instructions. Switching
  upstreams then happens in the gateway alone. Codex uses a remote native model
  catalog: model and alias changes appear on its next catalog refresh without
  rewriting client configuration. Codex may cache the picker list.
- **Protection against relays.** A relay sees every request in full and can
  rewrite every answer. Secrets & privacy swaps API keys, private keys, JWTs,
  connection-string passwords, Chinese resident ID numbers and bank card numbers
  for placeholders before a request leaves, so the relay never holds the real
  values. When an answer carries a tool call
  that downloads and runs code, sends out environment variables or credential
  files, reads private keys or installs a startup item or scheduled job,
  Dangerous commands cuts the answer off before the client can run it.
  The content filter deletes instructions hidden in invisible characters before
  a request leaves, can refuse prompt injection, and can delete or replace
  chosen words in requests and in the model's answers. Each protection starts in
  Monitor, which records and notifies, and is switched on one at a time; every
  rule has its own action.
- **Upstreams, cross-checked.** Each upstream is compared with the others
  serving the same model: answers naming a different model, reported input well
  above or below theirs and low prompt-cache reads are marked on its row in the
  upstream list, with the evidence and sample sizes on hover.
- **MCP servers, skills and hooks, scanned.** The MCP servers of fourteen
  clients side by side, with third-party servers marked. MiniMax Code can be
  managed directly with a previewed add/edit flow, and a chosen project can be
  scanned without writing to it; client configuration, skills, hooks and project
  instructions are checked for hidden characters, prompt injection, dangerous
  commands and overly broad permissions.
- **Every request traceable.** The rule a request matched, each upstream it
  tried, any conversion between API formats and how its cost was calculated;
  a finished request can be replayed against another upstream and compared
  side by side. The whole history can be searched, including the text of
  requests and answers.
- **Routing and failover.** Rules by model, tools, images, extended thinking
  and more. When an upstream fails before the answer begins the next one takes
  over, and each session stays on one upstream so its prompt cache keeps
  hitting. Auxiliary requests such as title generation can be answered locally.
- **Any upstream, any API format.** API keys, Amazon Bedrock, ChatGPT and Z.ai
  accounts, relays such as OpenRouter and local models, with conversion between
  the Anthropic, OpenAI and Gemini APIs.
- **Costs stated as they are.** Estimated amounts are marked and requests
  without a price are counted separately instead of as zero.
- **Remote core.** The gateway can also run on a Linux server; the app
  connects to it over an encrypted control channel.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/en/security-dark.png">
  <img src="docs/screenshots/en/security-light.png" alt="The security log: credentials replaced before a request left, one of them matched by a custom rule; a download-and-run tool call cut off; and hidden characters, a delete command and an injected instruction recorded. Each entry names the key, client, model and upstream of its request">
</picture>

## Install

On Windows, run `winget install thinkwatch-lite` in a terminal. [Windows installation guide](https://thinkwat.ch/docs/lite/install#winget)

| Platform | Architecture | Install |
|---|---|---|
| macOS 12 or later | ARM64 (Apple silicon) | `brew install --cask thinkwatchproject/tap/thinkwatch-lite`, or [`ThinkWatch-Lite-<version>-darwin-arm64.dmg`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest) |
| Windows 10 21H2 or later | x64 | Installer [`ThinkWatch-Lite-<version>-windows-x64-setup.exe`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest), or portable [`ThinkWatch-Lite-<version>-windows-x64-portable.zip`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest) |
| Windows 10 21H2 or later | ARM64 | Installer [`ThinkWatch-Lite-<version>-windows-arm64-setup.exe`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest), or portable [`ThinkWatch-Lite-<version>-windows-arm64-portable.zip`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest) |
| Linux | x86_64 / aarch64 | `curl -fsSL https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest/download/install.sh \| sh`, or [`ThinkWatch-Lite-<version>-linux-<arch>.AppImage`](https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases/latest) |

The gateway, [ThinkWatch Core](https://github.com/ThinkWatchProject/ThinkWatch-Core),
ships inside the app. The app is not signed by Apple or Microsoft, so the
first launch needs one extra step; [Install and update](https://thinkwat.ch/docs/lite/install)
covers it, along with how updates arrive. The interface is in English and
Simplified Chinese, and the app updates itself (a Homebrew installation
updates through Homebrew).

### Windows portable

Unzip and run `ThinkWatch Lite.exe`: no installation and no administrator
rights. Configuration, keys and request history stay in the `data\` folder next
to the program, apart from the installed copy's data, so the two keep separate
settings. The folder has to be writable.

Only one of the installed and portable copies runs at a time; opening the other
one offers to stop the running one and start it instead. `thinkwatch://` links
and launch at login always point to the copy that is running.

The portable copy has no system uninstaller. Uninstall it in Settings › Full
uninstall first, which restores connected clients and removes its launch at
login and other registry entries, then delete the whole folder.

### Uninstall

Uninstalling in Settings › Full uninstall restores connected clients, turns off
launch at login and can delete the data directory as well. Afterwards, move the
app to the Trash on macOS, or delete the AppImage file on Linux.

The installed copy on Windows can also be uninstalled through the system: the
uninstaller closes ThinkWatch Lite and does the same restoring and cleanup
first. With "Also delete data (configuration, API keys, request history)"
ticked it deletes `%APPDATA%\ThinkWatch` too, except when a client could not be
restored, in which case the data directory, with that client's backup, is kept.
The uninstaller runs as an administrator: when a standard account uninstalls
with an administrator's password, it restores the administrator's clients and
deletes the administrator's data instead, so uninstall in the app first in that
case.

## Privacy

ThinkWatch Lite sends no telemetry. AI requests go to the upstream services you
configure; Secrets & privacy can redact matching sensitive content locally
before it is sent, when enabled. The app and its bundled gateway are fully open
source under MIT. See the [Privacy Policy](PRIVACY.md) for data storage, network
connections, redaction defaults, and deletion controls.

## Documentation

- [Features](https://thinkwat.ch/docs/lite/features): every page, in detail
- [Install and update](https://thinkwat.ch/docs/lite/install)
- [Connecting to a remote core](https://thinkwat.ch/docs/lite/remote-core) and
  [server deployment](https://thinkwat.ch/docs/core/server-deployment)
- [Import links](https://thinkwat.ch/docs/lite/import-links), for relays and vendors
- [Architecture](https://thinkwat.ch/docs/lite/architecture)

## Build from source

```bash
pnpm install
bash src-tauri/scripts/fetch-core.sh
pnpm tauri dev
```

`fetch-core.sh` downloads the `twcore` release that `Cargo.lock` pins into
`src-tauri/resources/`. See [CONTRIBUTING.md](CONTRIBUTING.md) for the layout
of the repository and the checks to run before opening a pull request.

## Community and project links

- [AtomGit](https://gitcode.com/ThinkWatchProject/ThinkWatch-Lite) — A code
  hosting and collaboration platform for developers and open-source communities.
- [LINUX DO](https://linux.do) — A technology community for sharing development
  experience, open-source tools, and AI ideas and practices.

## License

MIT. See [LICENSE](LICENSE).
