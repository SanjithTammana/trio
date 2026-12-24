# Release

```mermaid
flowchart LR
  C[Change reaches main] --> T[Tests on Windows, macOS, Linux] --> Z[One zip with six programs] --> V[JetBrains verifier] --> R[GitHub release] --> U[IDEs offer the update]
```

| Step | How |
|---|---|
| Release | Merge into `main`. Workflow `build` does the rest; when a test fails, nothing is released |
| Version | `0.5.` and the number of the workflow run. For 0.6, change `VERSION` in `build.yml` and the default in `build.gradle.kts` |
| Change notes | `plugin.xml`, before you merge |
| Try a change first | Open a pull request. Its run keeps a `trio-plugin` zip and releases nothing |
| Take a release back | Delete it on GitHub: IDEs then see the one before as the latest. A plugin already updated stays until a higher version comes |
| How IDEs find it | `updatePlugins.xml` in the latest release, written by `tools/update-list.mjs` |

Later, for the JetBrains Marketplace: `gradlew signPlugin` needs `CERTIFICATE_CHAIN`, `PRIVATE_KEY`, `PRIVATE_KEY_PASSWORD`, and `gradlew publishPlugin` needs `PUBLISH_TOKEN`, in the environment and never in a file here. The first version goes up by hand.

Not signed yet: the plugin and the programs in it.
