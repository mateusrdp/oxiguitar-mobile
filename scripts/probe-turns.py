import importlib.util, io, subprocess, sys, time
from PIL import Image
apk, times = sys.argv[1], int(sys.argv[2])
sys.argv=["x",apk,"out"]
spec=importlib.util.spec_from_file_location("t","scripts/try-on-emulator.py"); t=importlib.util.module_from_spec(spec); spec.loader.exec_module(t)
def shot(): return Image.open(io.BytesIO(subprocess.run(["adb","exec-out","screencap","-p"],capture_output=True).stdout)).convert("RGB")
def bar(i):
    p=i.load(); return sum(all(abs(a-b)<6 for a,b in zip(p[x,y],t.BAR)) for x in range(0,i.width,40) for y in range(0,i.height,8))
t.out.mkdir(exist_ok=True); t.adb("root"); t.adb("wait-for-device"); t.install(apk); t.shell("settings put system accelerometer_rotation 0")
t.adb("push","fixtures/long-song.gp","/sdcard/Download/long-song.gp"); t.start(); time.sleep(5); print("opened",t.hand_over("long-song.gp"))
t.shell("wm density 320"); t.shell("wm size 2048x2732"); time.sleep(4); bad=0; t.adb("logcat","-G","16M")
for n in range(times):
    t.shell(f"settings put system user_rotation {1-n%2}"); time.sleep(2.5); i=shot()
    if bar(i)<20:
        time.sleep(4); i=shot()
        if bar(i)<20: bad+=1; i.save(f"out/bad-{n}.png"); print("no bar", n, flush=True)
late=t.shell("logcat -d -s RustStdoutStderr").count("size came late")
print(f"RESULT: {bad} of {times} turns without the bar; the size came late {late} times")
