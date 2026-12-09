# Claude Code background waits

BE-ENG-024 meets the register's Worker catalog and background wait check.
The live Worker used Claude Code 2.1.340 with `--model haiku`, resolved by
Claude to `claude-haiku-5-5`. [Measured results](background.json)

- Native Claude Bash returned a task ID. The Worker called
  `amplefile_engine_background_wait` and received that ID in `matched`. The
  Engine kept reading the stream after Claude returned its prompt result.
  The test then released a file gate. Each terminal notification updated the
  original Bash step once, with code 0 for success and 7 for failure. A
  separate native TaskStop run recorded one stopped notification and an
  interrupted Bash step. The vendor's two completed output files contained
  the fixture marker.
- An AmpleFile-owned job started through `job_start` with `wait=0`. The
  successful job ended 24.5 seconds after its Worker turn settled and supplied
  the marker and code 0 to one continuation in the same Chat and request.
  The failure supplied the marker and code 7. Stopping a third job through
  the host's `jobs.stop` operation supplied its existing output and stopped
  state once. It recorded SIGTERM and no numeric exit code. In the failure
  and stop runs, the driver observed that the Claude process had exited
  while the job was still running. Each job also recorded History coverage.

The released job contract calls for one delivery after the Worker turn
ends. For vendor-native waits the installed 0.4.1 adapter consumes
`task_notification` and reports outstanding opaque-ID tasks as lost on
unexpected stream exit. Live Claude sent no PID. Its native waits in this
run completed on the open stream. The detached PID and opaque-ID
disconnect cases are exercised by the Engine's `harness_protocols` suite.
Antigravity's native wait has protocol coverage and still needs a signed-in
live run. [Released job contract](../../../../docs/background-jobs.md)

The driver used the installed Engine host socket to register disposable
Connected Folders and submit Worker turns. A stream proxy forwarded Claude
Code I/O unchanged and recorded the scoped task notifications and tool
results. To repeat the native cases, ask Claude to start a Bash job gated
by a missing file, register the returned task ID, and finish its reply.
Create the gate file once the prompt result arrives while the turn is
still running. For Stop, ask Claude to call TaskStop after the wait
registers. For output across process exit, ask Claude to start a sleeping
AmpleFile job with `wait=0` and finish its reply. Verify the job journal,
output, continuation turn, and request identity after it settles.
