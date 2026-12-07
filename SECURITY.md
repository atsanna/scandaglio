# Security

## Reporting a vulnerability

If you find a security problem, **do not open a public issue**. Use the private
vulnerability reporting of the platform hosting the repository (for example
«Report a vulnerability» in the Security tab), so the problem can be fixed
before it is made public.

If you can, include: the version or commit, how to reproduce the problem, what
it allows an attacker to do and, if you have one, a proposed fix.

## Supported versions

Problems are fixed on the latest version of the main branch.

## Dependencies

Libraries are checked with `cargo audit` against the RustSec database. The few
exceptions (advisories with no fixed version, in code Scandaglio does not run,
or unmaintained libraries with no known flaws) are listed, with the reason, in
`.cargo/audit.toml`.

## Notes for whoever installs

- The **administration** should be protected with a password
  (`scandaglio password`): only its Argon2id hash is stored, sessions expire and
  wrong attempts are slowed down. Without a password it stays open only on a
  local address; with `admin.allow_remote = true` it shows nothing until the
  password is set. Even so, it is better kept on a trusted network (with Docker,
  `SCANDAGLIO_ADMIN_ALLOW`).
- **API keys** (AI overview) are written in the configuration, which is saved
  readable only by its owner, or read from an environment variable; they do not
  end up in the logs.
- Pages of the **offline packages** are served in a sandbox (Content Security
  Policy): no scripts, no requests to other sites, no access to the site's
  cookies.
- The **crawler** does not download addresses on the internal network
  (localhost, private networks, `.local` names…), not even after a redirect:
  `crawl.allow_private_hosts` allows it only for those who deliberately want to
  index their own network.
