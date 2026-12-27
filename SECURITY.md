# Reporting a security concern

Stane is experimental. The current development line is the focus for fixes. There is no supported production release or promised response time yet.

## Report privately

If an agent can act without authority, obtain protected data, reuse approval or cause an incorrect write, please keep the details out of issues, pull requests and public discussions.

Use **Security → Report a vulnerability** on the project repository when available. If that option is unavailable, ask the maintainer, Oliver Denness, for a private contact route without sharing any details of the issue.

Include the affected revision, platform, what you expected, what happened and a minimal synthetic reproduction. Remove credentials, customer data and identifying logs. Test only in a disposable environment you control. If a real credential is involved, have its owner revoke or rotate it immediately.

## What maintainers verify

Confirm the report with invented input. Identify the affected decision, caller, destination and reachable versions. Check whether any effect actually occurred, add a regression test and coordinate remediation with the reporter before publication.

The interpreter evaluates rules. The host controls facts, identity and approval. A protected writer needs exclusive control of the destination. An agent with an independent route can bypass the check. See [the design method](docs/DELIVERY.md) and [language specification](docs/SPECIFICATION.md).
