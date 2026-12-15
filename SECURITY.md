# Security Policy

## Supported versions

Only the latest release (and the `main` branch) receives fixes.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem.

Use GitHub's private reporting instead: open the **Security** tab of this repository and choose **Report a vulnerability**. Include what you found, how to reproduce it, and which Windows build you used.

You can expect a first answer within a few days. Once a fix is available, the report will be disclosed together with the release notes.

## What counts

The app runs as administrator and edits system-wide registry settings, removes app packages and runs PowerShell. Reports about the following are especially welcome:

- a tweak or catalog entry that could be abused to run code or weaken the system without the user's knowledge;
- unsafe handling of paths, registry hive loading, or PowerShell command construction;
- anything that lets a non-administrator gain administrator rights through the app.

Tweaks that behave as described but that you consider unwise (for example, one that disables a security feature on purpose) are better raised as a normal issue.
