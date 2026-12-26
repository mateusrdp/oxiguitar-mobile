"""Throwaway: turn the screen many times and see whether the bar is there."""
import re, subprocess, sys, time, io
from PIL import Image
APP="io.github.mateusrdp.oxiguitar"; BAR=(0x2B,0x2C,0x30)
name, apk, times = sys.argv[1], sys.argv[2], int(sys.argv[3])
def sh(c): return subprocess.run(["adb","shell",c],capture_output=True,text=True).stdout
def shot():
    return Image.open(io.BytesIO(subprocess.run(["adb","exec-out","screencap","-p"],capture_output=True).stdout)).convert("RGB")
def bar(i):
    p=i.load(); return sum(all(abs(a-b)<6 for a,b in zip(p[x,y],BAR)) for x in range(0,i.width,40) for y in range(0,i.height,8))
sh("wm size reset; wm density reset; settings put system accelerometer_rotation 0; settings put system user_rotation 0")
subprocess.run(["adb","uninstall",APP],capture_output=True)
print(subprocess.run(["adb","install","-r",apk],capture_output=True,text=True).stdout.strip())
import importlib.util
sys.argv=["x",apk,"out"]
spec=importlib.util.spec_from_file_location("t","scripts/try-on-emulator.py"); t=importlib.util.module_from_spec(spec); spec.loader.exec_module(t)
t.adb("root"); t.adb("wait-for-device"); t.adb("push","fixtures/long-song.gp","/sdcard/Download/long-song.gp"); t.start(); time.sleep(5)
print("opened", t.hand_over("long-song.gp")); time.sleep(3); print("bar at first", bar(shot()))
MODES={"turned only":[("",0),("",1)],"size, then turned":[("1600x2560",1),("2048x2732",0)],"turned, then size":[("1600x2560",1),("2048x2732",0)]}
sh("wm density 320")
for mode,steps in MODES.items():
    sh("wm size 2048x2732"); time.sleep(4); bad=0
    for n in range(times):
        for size,r in steps:
            if mode=="turned, then size":
                sh(f"settings put system user_rotation {r}"); time.sleep(3); sh(f"wm size {size}")
            else:
                if size: sh(f"wm size {size}"); time.sleep(3)
                sh(f"settings put system user_rotation {r}")
            time.sleep(4); i=shot()
            if bar(i)<20:
                bad+=1; k=f"{mode.replace(', ','-').replace(' ','-')}-{n}-{r}"; i.save(f"out/{k}.png"); d=sh("dumpsys SurfaceFlinger"); open(f"out/{k}.txt","w").write(d)
                print("no bar", mode, n, r, [m for m in re.findall(r"z=    21000.*?(crop=\([^)]*\))",d)], flush=True)
    print(f"RESULT {mode}: {bad} of {len(steps)*times}", flush=True)
