# Indexed idle on Fedora

The installed Fedora 0.4.1 application and native GPUI app opened the same disposable profile. It has one file window, a registered Connected Folder, an external Pi installation, a prior Worker Chat with six messages and a three-file index. Before sampling, a ranked query had to find worker-created.txt using hybrid ranking with eight of eight embedded chunks. The same Chat and index had to be usable at the end.

| Build | Median PSS at 60–120 s | Median RSS at 60–120 s | Observed family CPU over 10 min |
| --- | ---: | ---: | ---: |
| [Installed release](linux-release.json) | 689.95 MiB | 1,271.46 MiB | 18.64 s |
| [Installed release, second launch](linux-release-reopened.json) | 524.75 MiB | 1,189.20 MiB | 24.47 s |
| [First native build](linux-before-idle-release.json) | 757.77 MiB | 796.18 MiB | 0.17 s |
| [Native with idle worker release](linux-native.json) | 85.26 MiB | 110.75 MiB | 0.17 s |

The first native run identified a resident embedding subprocess. The Engine now lets that process exit after a minute with no active inference. In the fixed run the subprocess was last observed at 55 s. At 120 s the application family contained the desktop and Engine. After 600 s the verifier submitted a different query and required a complete hybrid result, exercising the model reload. The first release run repeated its initial query. The second release session exercised the same fresh query as the native session and returned the expected result. Each receipt retains all 121 five-second process samples, the index coverage at both endpoints and the sampled CPU ticks. The CPU figure sums each observed process’s last minus first cumulative CPU ticks. Short-lived processes between samples can escape that count.

Each row is one application session on Xvfb with software Vulkan and warm caches. The sampling points within a session share one process lifetime. Independent repetitions, a second window and physical-display measurements are separate scorecard gates.

Use the profile_journey command in the window benchmark crate with native-idle or release-idle, the matching desktop and CLI, a disposable installed-smoke profile and a fresh JSON output path. Run one app at a time against the profile. [Build and profile setup](../profile/README.md)
