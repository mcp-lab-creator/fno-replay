# Security policy

## Supported versions

fno-replay is pre-alpha. Only the latest commit on `main` receives security fixes.

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report privately through GitHub: go to the repository's **Security** tab and choose **Report a vulnerability**, or use this link:

https://github.com/mcp-lab-creator/fno-replay/security/advisories/new

Please include:

- what the problem is and what an attacker could do with it,
- steps or a minimal input file that reproduces it,
- the commit or version you tested.

This project is maintained by volunteers on a best-effort basis. You will get a reply in the advisory thread, and a fix will be coordinated there before anything is disclosed publicly.

## What counts

In scope, for example:

- input data (CSV files) that makes the library crash, hang, or use unbounded memory,
- a way for a strategy to see bars that have not closed yet (look-ahead) through the public API,
- problems in the build, CI or release process that could let someone ship altered code.

Not security issues (please open a normal issue instead):

- wrong prices, charges or simulation results, unless caused by one of the above,
- problems in your own market data files.

## Disclaimer

fno-replay is for education and research. It does not place real orders and is not investment advice.
