# Side Door

A private inbox where you give people a link instead of your phone number.

> **Status: early building.** There's nothing to use yet. The lock core is here, and
> a relay that only answers the computer it runs on. The rest will be added one stage
> at a time. The design has not been
> independently reviewed, so don't rely on it for anything sensitive.

## The idea

Each person you want to hear from gets their own link. They open it in a browser,
with nothing to install and no sign-up, and knock. You decide whether to let them in.
When you're done, you shut that one link off and the rest keep working.

## Planned for the first version

- One link or QR code per person, which works once
- Knock, then approve or decline
- End-to-end encrypted text chat
- Matching words both people can read aloud to check nobody is in the middle
- Shut off, block and report
- Disappearing messages and a panic wipe
- Alerts that only say "New message"

Left out on purpose: photos and files, group chats, public links, and "typing",
"online" or "delivered" signs.

## How it is meant to work

- Each link carries a fingerprint of the owner's public keys, in the part after the
  `#`, which browsers don't send to a server. The relay holds those public keys until
  someone knocks. They can't open messages, and the fingerprint gives away any swap.
- All encryption goes through [OpenMLS](https://github.com/openmls/openmls), using
  a quantum-safe setting that is still a draft standard. Side Door adds no encryption
  of its own.
- Every locked message is the same size. The relay can still see which mailbox it's
  for, and how many times a chat has changed keys.
- Apart from those public keys, the relay only holds locked messages. It deletes them once they are delivered,
  or after 7 days at most.

## What it won't be able to promise

- Someone who broke into the host of the guest's web page could serve a bad copy.
- The other person can always copy or photograph a message.
- While you're connected, the server can still see internet addresses and timing,
  even though it is designed not to store them.

## Layout

| Folder | What goes there |
| --- | --- |
| [`core/`](core/) | Rust: keys, locking and opening, shared by both ends |
| [`relay/`](relay/) | Rust: the server that holds locked messages |
| [`alerts/`](alerts/) | Rust: the helper that sends phone alerts |
| [`guest/`](guest/) | TypeScript: the guest's web page |
| [`app/`](app/) | Expo and TypeScript: the owner's iPhone app |
| [`desk/`](desk/) | A test-only owner screen for a desktop browser |
| [`checks/`](checks/) | Scripts that test and attack everything above |
| [`docs/`](docs/) | Design notes and the list of what the server keeps |

## License

No license has been chosen yet, so all rights are reserved for now.
