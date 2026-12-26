# irodori-cpu binary component

This component contains the unmodified `irodori-cpu` executable extracted from
an official `nyosegawa/irodori-cpu` 0.2.1 release for Linux. `bundle.json`
records the selected archive, its SHA-256, the source commit and the hashes of
the files included here. No speech model, fast decoder weight file or voice
recording is included. This is an ASTAROT packaging component for Linux only;
upstream does not support Windows.

Upstream source: https://github.com/nyosegawa/irodori-cpu
Commit: 471bd7beacfff0463167534748e69a544b528e4b
Release: https://github.com/nyosegawa/irodori-cpu/releases/tag/v0.2.1

The component includes the following code; preserve the accompanying notices:

- irodori-cpu: Apache License, Version 2.0; `irodori-cpu-LICENSE`.
- Statically linked GCC runtime libraries: GNU GPL version 3 with the GCC
  Runtime Library Exception version 3.1. Both `GCC-COPYING3` and
  `GCC-COPYING.RUNTIME` are included. The inspected official Linux x64 binary
  identifies GCC Ubuntu 11.4.0-1ubuntu1~22.04.4. The license documents are from
  the GCC 11.4.0 release:
  https://github.com/gcc-mirror/gcc/tree/releases/gcc-11.4.0 .

The Linux build links libstdc++ and libgcc statically and dynamically links
glibc (`libc.so.6`) and `libm.so.6` (requiring glibc 2.34 or newer). Those OS
libraries are not redistributed in this component. Models and optional codec
decoders downloaded with user consent have their own licenses.
