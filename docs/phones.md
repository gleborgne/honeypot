[Documentation](README.md) / Phones

# Use HoneyPot from a phone

The phone shows your tasks and the requests waiting for you. You can answer them, write to the agents,
chat, and create, start, plan or pause a task, also from a GitHub or Azure DevOps ticket. It also shows what is new since your last visit, the logbook (which you can correct)
and the documents of a task, its points (note, photograph, send, judge) and the review of its work,
request by request. You can ask another agent for a review, choose the remarks to fix, start a team of
agents, follow it, and say which version of a file to keep. **Projects** opens the sheet of each project:
its chats, memory, pull requests and planned work. The PC must be on, with HoneyPot running.

Phone access is off until you open it in **Configuration → Phones**.

## Choose a network

| | Tailscale | Home Wi-Fi |
|---|---|---|
| Works | everywhere | on the same network only |
| Encrypted | yes | **no** |
| Notifications | yes | no |
| Installs like an app | yes | no, it stays in the browser |
| To prepare | [Tailscale](https://tailscale.com/download) on the PC and the phone, with the same account | nothing on the phone |

**Tailscale** needs HTTPS certificates: turn them on once in the DNS page of the Tailscale console.
The name of the PC and of your Tailscale network are then written in a public certificate log, for good.

**Home Wi-Fi**: someone on the same network could read what goes through, or take the place of the
phone. Use it only on a network you trust. If the phone cannot reach the PC, use **Allow in the firewall**
on the same page: it adds one Windows rule, for private networks only.

## Pair a phone

1. In **Configuration → Phones**, open a network, then show the code.
2. Scan the QR code with the camera of the phone. With Tailscale, add the page to the home screen and open it.
3. Type the six digits. They work once, for two minutes.

A pairing works on one network. To use the other one too, pair the phone again: it then has two lines in
the list of paired phones, each with its own access.

## Get notifications

With Tailscale, open the settings of the page on the phone and tap **Turn on notifications**. The phone
rings when an agent waits for your answer and the page is closed. On an iPhone, first add the page to the
home screen and open it from there. The notification goes through Apple, Google, Mozilla or Microsoft,
and is empty: it says nothing about your task. The PC must be on.

## What a phone cannot do

A phone cannot open a terminal, change the configuration, edit the instructions or the shared files of a
project, or allow a command "always".
It asks for a second yes before what cannot be undone, such as a push. It says which version of a file
to keep, but the two versions are put together on the PC or by the supervisor.

Anyone who holds the unlocked phone can answer your agents. If you lose it, cut the access of **every
line** of that phone on the same page (one per pairing): each stops at once, the others keep working.
