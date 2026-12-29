# Code signing policy

This page describes who may sign the Windows files of hamterm, how they are built and which connections hamterm makes.

::: info Current status
The Windows installer is **not signed yet**. The rules on this page apply from the first signed release. What Windows shows until then is described under [Installation](../start/installation#windows).
:::

## Signature

Signed releases use this service: Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Windows then shows **SignPath Foundation** as the publisher.

- Only the program and the installer of hamterm are signed, both built from the [public source code](https://github.com/OE2WAO/hamterm).
- They are built on GitHub's servers, not on a private computer.
- Every signature is approved by hand.

## Roles

| Role | Who |
|---|---|
| Authors and reviewers | [OE2WAO](https://github.com/OE2WAO) |
| Approvers | [OE2WAO](https://github.com/OE2WAO) |

Contributions from others are reviewed before they are accepted.

## Privacy {#privacy}

hamterm has no user account, no advertising and no usage statistics. It does not report anything about how you use it.

Data leaves your computer only through functions you set up, switch on or open yourself:

| Function | Goes to | What is transmitted |
|---|---|---|
| Ports, connections, beacons | your radio, or the other side you entered | callsign and content; **anyone can receive radio transmissions** |
| APRS over the internet or HAMNET, off by default | the APRS-IS servers in the list | callsign, messages and, if the beacon is on, your position; **this data is public** and also appears on websites |
| Opening the map | the servers of the [map sources](../aprs/sources) | the map section shown |
| Mail | the mailbox or mail service you set up | login and your mail |
| Update check, only after you agree | GitHub | no callsign or other details |
| Opening links and this help | the website in question, in your browser | what your browser sends |

Every server you connect to over the internet also sees your IP address. For GitHub, its [privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) applies.

hamterm uses the WebView2 component from Microsoft for its window. If it is missing, the installer downloads it from Microsoft.

Your settings, contacts, log and mail stay on your computer. Passwords are kept in the operating system's keyring.

## Removing hamterm

How to uninstall hamterm and delete its data is described under [Installation](../start/installation#uninstall).

## Reporting a problem

If you think a signed file did not come from this project or behaves suspiciously, please [report it confidentially](https://github.com/OE2WAO/hamterm/security).
