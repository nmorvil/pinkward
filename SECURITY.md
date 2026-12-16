# Security policy

## Supported versions

Security fixes are applied to the latest commit on the `main` branch. Older commits, forks and deployed instances are
not supported.

## Reporting a vulnerability

Do not open a public issue for a security problem.

Report it privately through GitHub's private vulnerability reporting: open the repository's **Security** tab, then
**Report a vulnerability** (<https://github.com/nmorvil/pinkward/security/advisories/new>). Include the affected
commit, what an attacker could do and how to reproduce it. The maintainers will discuss and fix the issue in a
private advisory before any disclosure.

## Scope

- The repository's code, Dockerfile and Compose configuration are in scope.
- A fork's Riot API key, deployment, data directory, reverse proxy and access configuration are the fork's own
  responsibility. Never publish a key, a `.env` file or the contents of `secrets/`; if a key leaks, revoke it with
  Riot Games.
- The public demo at <https://pinkward.gulli.ovh> runs the same code: report issues in the code here, not attacks on
  its users or on Riot's systems.
