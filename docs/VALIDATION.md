# Studio redesign validation

The Windows and Android builds use the existing egui, Camera2, and MediaCodec pipelines. The phone publishes an optional rotation hint and lens capabilities using the existing control message. Older Windows receivers ignore the new fields. Older phones still work with manual rotation.

## Checks

- Windows passed all 37 Rust release tests with Media Foundation required. The optimized executable built successfully and ran with both compact and wide layouts. Tests cover format changes, reconnect, both portrait webcam modes with a mock shared-memory consumer, and the FFmpeg fallback.
- Android passed all 15 unit tests, debug lint, and release assembly. The R8 release APK measured 337,277 bytes, up from 332,309 bytes.

- The local mock sender emitted a portrait H.264 configuration and keyframe over TCP, applied a landscape format change, closed the connection on schedule, and accepted a second connection.
- The installed FeatherCam DirectShow filter accepted 1280x720, 720x1280, and 1080x1920 at 30 fps in FFmpeg. Each request returned eight samples. This tests negotiation, which can succeed while the filter is showing standby.
- The driver download-only command verified the pinned UnityCapture DLL. Installer compilation requires Inno Setup 6, which was unavailable on the test machine.

## Device coverage

ADB reported no Android device. USB and LAN streaming with a phone, mDNS discovery, phone rotation during streaming, local camera controls, blackout, and device temperatures still need a physical-device run. OBS, Zoom, Discord, and browser capture need separate compatibility checks.

Android still encodes in the sensor's supported format. Portrait pixels are produced on Windows after decode. The Android viewfinder tracks the display independently of the Windows transform. Native portrait webcam mode requires a matching DirectShow request. For the padded landscape canvas, choose a 16:9 format in the consumer.

## Windows measurements

CPU is the process's CPU time over three seconds, expressed as a percentage of one logical core. The live comparison used the same window size and a local 1280x720 H.264 sender at 30 fps, rotated to 720x1280 in both builds. The virtual webcam had no consumer during that comparison. Screenshots came from real Windows builds. The capture copies used separate instance guard names so the running app could stay open.

| Measurement | Before | After |
| --- | ---: | ---: |
| Release executable | 17,536,060 bytes | 17,605,483 bytes |
| Idle working set at each build's default window size | 79.4 MiB | 85.5 MiB |
| Idle CPU sample at each build's default window size | 3.6% | 2.6% |
| Window shown, first sampled idle launch | 460 ms | 2,095 ms |
| Live 720p30 working set | 125.6 MiB | 131.4 MiB |
| Live 720p30 CPU sample | 169.8% | 84.9% |
| Live 720p30 receiver rate | 30 fps | 30 fps |

These are single-machine spot checks. The idle launch sample includes a wider default window in the new build, and a subsequent compact launch took 361 ms. The 720p30 redesign screenshot showed an estimated 25 ms and zero receiver queue drops at capture. That estimate is based on stream timing and cannot measure physical camera-to-display delay.

The 1080p60 preset produced a 1080x1920 preview. With the standard local mock, the baseline displayed 10 fps and the new build displayed 24 fps at capture. An ultrafast x264 mock run incurred receiver queue drops. Sustained 60 fps still needs a separate hardware sender and a longer run.

[Before](screenshots/windows-before.png) | [Wide studio](screenshots/windows-after.png) | [Compact studio](screenshots/windows-compact.png) | [720p portrait mock feed](screenshots/windows-portrait.png) | [1080p portrait mock feed](screenshots/windows-portrait1080.png)
