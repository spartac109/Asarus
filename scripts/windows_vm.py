"""Boot an isolated Windows installer. HMP keyboard and screenshot controls via target/win.keys."""
import subprocess, time, shutil, sys
from pathlib import Path
import os
os.chdir("target")
tools=Path("tools/qemu")
disk=Path("win-test.qcow2")
if not disk.exists():
    subprocess.run([tools/"qemu-img.exe","create","-f","qcow2",disk,"36G"],check=True)
vars=Path("win-test.fd")
if not vars.exists():
    shutil.copyfile(tools/"share/edk2-i386-vars.fd",vars)
args=[tools/"qemu-system-x86_64.exe","-L","tools/qemu/share","-machine","q35,accel=tcg","-m","4096","-cpu","max","-smp","2",
    "-display","none","-nic","none","-monitor","stdio","-serial","file:win.log",
    "-drive","file=win-test.qcow2,format=qcow2,if=none,id=osdisk,cache=writeback","-device","nvme,drive=osdisk,serial=ASARUS36,bootindex=2"]
if "--bios" not in sys.argv:
    args+=["-drive","if=pflash,unit=0,format=raw,readonly=on,file=tools/qemu/share/edk2-x86_64-code.fd",
           "-drive","if=pflash,unit=1,format=raw,file=win-test.fd"]
if "--installed" not in sys.argv:
    args+=["-device","qemu-xhci","-drive","file=Asarus-Windows10.img,format=raw,if=none,id=stick,snapshot=on",
           "-device","usb-storage,drive=stick,removable=on,bootindex=1"]
keys=Path("win.keys")
keys.write_text("")
with open("win-monitor.log","wb") as log,subprocess.Popen(args,stdin=subprocess.PIPE,stdout=log,creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0)) as vm:
    def send(s):
        vm.stdin.write((s+"\n").encode())
        vm.stdin.flush()
    last=0
    while vm.poll() is None:
        time.sleep(.25)
        if time.monotonic()-last>5:
            send("screendump win.ppm")
            last=time.monotonic()
        try:
            seq=keys.read_text().strip().split()
        except OSError:
            continue
        if seq:
            keys.write_text("")
            for key in seq:
                if key=="quit":
                    send("quit")
                    vm.wait(timeout=15)
                    break
                elif key.startswith("wait"):
                    time.sleep(float(key[4:]))
                elif all(c.isalnum() or c=="-" for c in key):
                    send("sendkey "+key)
                    time.sleep(.15)
            last=0
