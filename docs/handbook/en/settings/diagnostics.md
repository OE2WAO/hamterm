# Diagnostics

If something does not work, first try the “Common problems” sections in this handbook and [Troubleshooting for ports](../ports/troubleshooting). If that does not help, this is where you collect the details for an error report.

![Diagnostics](/shots/en/diagnostics.png)

## Reporting an error {#report}

1. Open **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]**.
2. Set **[[dg_level]]** to **[[dg_level_debug]]**.
3. Do again what does not work.
4. Click **[[dg_package_btn]]** and save the file.
5. Set the level back to **[[dg_level_info]]**.
6. Open **[[set_about]]** and, next to “[[ab_issues]]”, click **[[ab_issues_val]]**. You need a GitHub account for this.

Describe what you did, what you expected and what happened instead. The version is also shown under **[[set_about]]**.

## What is in the diagnostics package?

Logs, crash reports, your settings and details of the operating system. hamterm replaces your user name on the computer.

Passwords, contacts, the logbook, mails and backups are not included.

::: warning Take a look before publishing
The settings and logs contain your callsign, your location and the addresses of your ports, for example. Anyone can read a report on GitHub, including attached files. Open the ZIP file and check whether you want to show all of it.
:::

## Capture

A capture records all radio traffic. It helps when a connection to a particular station does not work.

1. Click **[[dg_capture_start]]**.
2. Repeat the connection.
3. Click **[[dg_capture_stop]]**.

It is the same capture as the **[[mon_capture]]** button in the [monitor](../monitor/). With **[[dg_include_captures]]** it goes into the diagnostics package.

**Switch this on only if the capture is needed.** It also contains messages from other stations and passwords sent in plain text. Do not attach it to a public report.
