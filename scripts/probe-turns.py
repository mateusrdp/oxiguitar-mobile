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
bad=late=0
for n in range(times):
    for w,h,r in ((1600,2560,1),(2048,2732,0)):
        sh("wm density 320"); sh(f"wm size {w}x{h}"); sh(f"settings put system user_rotation {r}"); time.sleep(4)
        i=shot()
        if bar(i) < 20:
            d=sh("dumpsys SurfaceFlinger"); time.sleep(6); again=shot(); healed=bar(again)>=20
            bad+=1; late+=healed
            i.save(f"out/{name}-{n}-{r}.png"); again.save(f"out/{name}-{n}-{r}-later.png")
            open(f"out/{name}-{n}-{r}.txt","w").write(d)
            print(name,n,r,"no bar; 6 s later:", "there" if healed else "still none", flush=True)
            for m in re.findall(r"[^\n]*(?:%s)[^\n]*\n(?:[^\n]*\n){0,12}"%re.escape(APP),d)[:4]: print("   ",m[:900])
print(f"RESULT {name}: {bad} of {2*times} turns without the bar, {late} of them came later")
