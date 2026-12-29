# Code signing and privacy

This page explains how to recognize a genuine Windows file of hamterm and which connections hamterm makes.

## Signature

The Windows installer is **not signed**. Windows therefore shows no publisher and may warn you when you start it. What to do then is described under [Installation](../start/installation#windows).

## Checking a download {#verify}

Download hamterm only from the [release page on GitHub](https://github.com/OE2WAO/hamterm/releases). Under "Assets", every file has a checksum that starts with `sha256:`.

Open PowerShell in the download folder and enter the following, using the name of your file:

```powershell
Get-FileHash .\hamterm_x64-setup.exe
```

If the value shown matches the one on GitHub, the file is unchanged. Upper and lower case do not matter.

[OE2WAO](https://github.com/OE2WAO) builds the Windows installer from the [public source code](https://github.com/OE2WAO/hamterm), GitHub builds the Linux packages. Contributions from others are reviewed before they are accepted.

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

If you think a file did not come from this project or behaves suspiciously, please [report it confidentially](https://github.com/OE2WAO/hamterm/security).
