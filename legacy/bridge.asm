; Shared scratch: 5000 drive, 5004 saved esp, 5010 disk-address packet,
; 5020 framebuffer, 5024 pitch, 5030 command, 5034 result.
bits 16
org 0x8000
    cld
    mov ax,0x2401
    int 0x15
    in al,0x92
    or al,2
    and al,0xfe
    out 0x92,al
    xor ax,ax
    mov es,ax
    xor ebx,ebx
; Require a contiguous usable range for the heap and Linux buffers.
memcheck:
    mov eax,0xe820
    mov edx,0x534d4150
    mov ecx,20
    mov di,0x5400
    int 0x15
    jc badmem
    cmp eax,0x534d4150
    jne badmem
    cmp dword [di+16],1
    jne next
    cmp dword [di+4],0
    jne next
    cmp dword [di],0x100000
    ja next
    cmp dword [di+12],0
    jne ready
    cmp dword [di+8],0x1c000000
    jae ready
next:
    test ebx,ebx
    jnz memcheck
badmem:
    mov ax,0x0e4d
    int 0x10
    int 0x18
ready:
    mov dword [0x5004],0
    mov dword [0x5020],0
    jmp enter32
align 8
gdt:
    dq 0,0x00cf9a000000ffff,0x00cf92000000ffff
    dq 0x00009a000000ffff,0x000092000000ffff
gdtr:
    dw $-gdt-1
    dd gdt
enter32:
    cli
    lgdt [gdtr]
    mov eax,cr0
    and eax,0xfffffff3
    or eax,3
    mov cr0,eax
    jmp dword 8:pm
bits 32
pm:
    mov ax,16
    mov ds,ax
    mov ss,ax
    mov es,ax
    mov fs,ax
    mov gs,ax
    mov eax,cr4
    or eax,0x600
    mov cr4,eax
    cld
    mov esp,[0x5004]
    test esp,esp
    jnz .resume
    mov esp,0x8fff0
    mov eax,0x10000
    call eax
    ud2
.resume:
    popad
    ret
times 0x200-($-$$) db 0
; Rust calls 0x8200 as an extern "C" fn().
bridge:
    cmp byte [0x5030],7
    jne .normal
    mov esi,0x100000
    mov edi,0x20000
    mov ecx,[0x5038]
    cld
    rep movsb
.normal:
    pushad
    mov [0x5004],esp
    mov ax,32
    mov ds,ax
    mov es,ax
    mov ss,ax
    mov fs,ax
    mov gs,ax
    jmp 24:pm16
bits 16
pm16:
    mov eax,cr0
    and eax,0xfffffffe
    mov cr0,eax
    jmp 0:rm
rm:
    xor ax,ax
    mov ds,ax
    mov es,ax
    mov ss,ax
    mov fs,ax
    mov gs,ax
    mov esp,0x7c00
    sti
    mov al,[0x5030]
    cmp al,1
    je read
    cmp al,2
    je getkey
    cmp al,3
    je video
    cmp al,4
    je boot
    cmp al,5
    je text
    cmp al,7
    je windows
    int 0x19
windows:
    mov ax,3
    int 0x10
    xor ax,ax
    mov ds,ax
    mov es,ax
    mov dl,[0x5000]
    mov [0x7c40],dl
    mov si,0x7c00
    mov bp,si
    cld
    jmp 0x2000:0
read:
    mov si,0x5010
    mov dl,[0x5000]
    mov ah,0x42
    int 0x13
    setnc [0x5034]
    jmp enter32
getkey:
    xor ax,ax
    int 0x16
    mov [0x5034],ax
    jmp enter32
text:
    mov ax,3
    int 0x10
    jmp enter32
video:
    mov dword [0x5020],0
    mov di,0x5400
    mov dword [di],'VBE2'
    mov ax,0x4f00
    int 0x10
    cmp ax,0x4f
    jne enter32
    lfs si,[0x540e]
    mov bp,256
.try:
    dec bp
    jz enter32
    mov cx,[fs:si]
    add si,2
    cmp cx,0xffff
    je enter32
    push fs
    push si
    push cx
    push bp
    mov di,0x5600
    mov ax,0x4f01
    int 0x10
    pop bp
    pop cx
    pop si
    pop fs
    cmp ax,0x4f
    jne .try
    mov ax,[0x5600]
    and ax,0x91
    cmp ax,0x91
    jne .try
    cmp word [0x5612],800
    jne .try
    cmp word [0x5614],600
    jne .try
    cmp byte [0x5619],32
    jne .try
    cmp word [0x5610],3200
    jb .try
    mov bx,cx
    or bx,0x4000
    mov ax,0x4f02
    int 0x10
    cmp ax,0x4f
    jne enter32
    mov eax,[0x5628]
    mov [0x5020],eax
    mov ax,[0x5610]
    mov [0x5024],ax
    jmp enter32
boot:
    mov ax,3
    int 0x10
    cli
    mov dl,[0x5000]
    mov ax,0x7000
    mov ds,ax
    mov es,ax
    mov ss,ax
    mov fs,ax
    mov gs,ax
    mov esp,0xdff0
    cld
    jmp 0x7020:0
