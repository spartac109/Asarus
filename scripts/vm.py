"""Headless BIOS/UEFI smoke test. No network, physical devices or persistent disk writes."""
import argparse
import os
from pathlib import Path
import subprocess
import time

p = argparse.ArgumentParser()
p.add_argument('firmware', choices=['bios','uefi'])
p.add_argument('--ram',default='512M')
p.add_argument('--usb',action='store_true')
p.add_argument('--image',default='target/asarus-preview.img')
p.add_argument('--keys',default='ret,up,ret')
p.add_argument('--delay',type=int,default=10)
p.add_argument('--wait',type=int,default=38)
args=p.parse_args()
mode=args.firmware
qemu=Path(os.environ.get('QEMU_DIR','target/tools/qemu')).resolve()
img=Path(args.image).resolve()
if not img.is_file() or img.suffix!='.img':
    raise ValueError("Use a regular .img file")
cmd=[str(qemu/'qemu-system-x86_64.exe'),'-L',str(qemu/'share'),'-machine','pc,accel=tcg',
    '-cpu','max','-m',args.ram,'-nic','none','-display','none','-no-reboot','-monitor','stdio',
    '-serial',f'file:{mode}.serial']
if args.usb:
    cmd+=['-device','qemu-xhci','-drive',f'file={img},format=raw,if=none,id=stick,snapshot=on',
          '-device','usb-storage,drive=stick,removable=on,bootindex=1']
else:
    cmd+=['-drive',f'file={img},format=raw,if=ide,snapshot=on']
if mode=='uefi':
    cmd+=['-drive',f'if=pflash,unit=0,format=raw,readonly=on,file={qemu}/share/edk2-x86_64-code.fd',
          '-drive',f'if=pflash,unit=1,format=raw,snapshot=on,file={qemu}/share/edk2-i386-vars.fd']
with open(f'target/{mode}.monitor','wb') as log,subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=log,
        cwd='target',creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0)) as vm:
    def command(s):
        vm.stdin.write((s+'\n').encode())
        vm.stdin.flush()
    def snap(label):
        command('screendump '+mode+label+'.ppm')
        time.sleep(.45)
    try:
        time.sleep(args.delay)
        snap('-menu')
        for i,key in enumerate(filter(None,args.keys.split(','))):
            command('sendkey '+key)
            time.sleep(.65)
            if i==0:
                snap('-options')
        time.sleep(args.wait)
        snap('-result')
    finally:
        if vm.poll() is None:
            command('quit')
            try:
                vm.wait(timeout=6)
            except subprocess.TimeoutExpired:
                vm.kill()
if vm.returncode:
    raise SystemExit(vm.returncode)

