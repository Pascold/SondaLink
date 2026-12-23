# Security Policy

## Supported versions

Only the latest release receives fixes. There is no release yet; until
then, problems are fixed on the `main` branch.

## Scope

SondaLink connects to SSH and FTP servers with the credentials you enter
and copies files between them and your computer. Problems that are in scope
include, for example: a password written to a file or a log instead of the
system password store, a changed host key or certificate that is accepted
without asking, a connection that falls back from TLS to plain FTP, a
server that makes SondaLink write outside the chosen folder, or a file that
is damaged or lost without an error.

Not considered a vulnerability: what an account can do with its own rights
on a server, and settings you choose yourself, such as using FTP without
encryption.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through
[GitHub private vulnerability reporting](https://github.com/Pascold/SondaLink/security/advisories/new)
(**Report a vulnerability** in the **Security** tab).

Include the SondaLink version, your operating system, the server software
and its version, steps to reproduce and the impact you expect. You will get
an answer within a week; once a fix is available it is released and credited
in the changelog unless you prefer to stay anonymous.
