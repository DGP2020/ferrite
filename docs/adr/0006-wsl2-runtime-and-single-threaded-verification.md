# Linux Verification Environment and Single-Threaded Execution

AddressSanitizer and UndefinedBehaviorSanitizer runtimes are available in standard Linux environments (`docker/Dockerfile`, `.github/workflows/ci.yml`), whereas Windows MinGW lacks `-lasan` / `-lubsan` and uses OS guard pages plus `-ftrapv` instead. Ferrite runs heavy compilation and differential verification sequentially to keep memory usage bounded across both Linux containers (`--network none`) and local developer machines.
