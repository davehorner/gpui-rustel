# Native Android GPU regression probe

Headless Vulkan tests for the renderer failures reproduced on the Adreno 619.
Uses Nightshade's actual shader sources and the APK's maintained wgpu-hal patch.
No browser or Android activity is involved.

```powershell
python android/build.py --gpu-probe
adb push target/android-native/aarch64-linux-android/prototype/rustel-gpu-probe /data/local/tmp/
adb push "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" /data/local/tmp/
adb shell chmod 755 /data/local/tmp/rustel-gpu-probe
adb shell "LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/rustel-gpu-probe matrix"
adb shell "LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/rustel-gpu-probe animation"
adb shell "LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/rustel-gpu-probe indirect"
adb shell "LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/rustel-gpu-probe culling"
adb shell "LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/rustel-gpu-probe hiz"
```

Set `ANDROID_NDK_HOME` to the installed NDK directory for the runtime copy.
`CARGO_TARGET_DIR` changes the build output root, as it does for the APK.

- `matrix`: GPU readback of the original skinning shader's matrix product,
  checked against a known rotation/scale/translation result.
- `animation`: GPU readback of a joint sampled halfway between two translation
  keyframes, including its scale and affine matrix layout.
- `indirect`: the original wgpu validator shader with the unchecked runtime
  settings used internally. Valid commands must survive both ordinary and packed
  high-bit metadata; an out-of-range command must become zero.
- `culling`, `hiz`: compile the original mesh-culling and Hi-Z SPD shaders.
  These two modes check pipeline creation, not image correctness.

Before the backend fix, matrix loads/stores lost data, animation and culling
pipeline creation crashed inside the Qualcomm compiler, and the unchecked
indirect validator changed `[1728, 1, 0, 0, 0]` into `[0, 1, 0, 0, 0]`.
The checked version of the same validator preserved the command. The patch
normalizes SPIR-V function calls/access chains and retains checked buffer
generation on Android Qualcomm devices. It keeps indirect validation enabled.
