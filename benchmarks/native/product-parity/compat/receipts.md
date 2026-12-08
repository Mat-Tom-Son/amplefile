# Receipt journal compatibility

The fixture in the CLI integration suite is synthetic. Its Settings, Work UI, and ordinary UUID entries follow the version 3 writer in Linux 0.4.1's `src/local/cli/act-receipts.ts` and the callers in `src/local/api/prepared-act-adapters.ts`, `request-routes.ts`, and `conversation-clients.ts`. The suite starts the native host in an isolated subprocess and reads all three identifiers through the built CLI. The malformed complete line precedes a valid dated record outside the replay window.

The host tests cover both ways of dating damage, using the next readable line or the file modification time. A fault injection writes half a terminal line. The caller keeps the effect's result, receives a warning if the effect succeeded, and can send a new act. After reopening, the two interrupted receipt writes still show accepted records and the later act has its settled receipt.
