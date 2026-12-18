; Asarus MBR. LBAs 1..8 contain the real-mode bridge, 9..648 the Rust stage.
bits 16
org 0x7c00
    jmp 0:init
init:
    cli
    xor ax, ax
    mov ds, ax
    mov ss, ax
    mov sp, 0x7c00
    sti
    mov [0x5000],dl
    mov si,dap
    mov ah,0x42
    int 0x13
    jc error
    mov word [dap+6],0x1000
    mov dword [dap+8],9
load:
    mov word [dap+2],64
    mov si,dap
    mov dl,[0x5000]
    mov ah,0x42
    int 0x13
    jc error
    add dword [dap+8],64
    add word [dap+6],0x800
    cmp word [dap+6],0x6000
    jb load
    jmp 0:0x8000
error:
    mov ax,0x0e45
    int 0x10
    int 0x18
align 4
dap: db 16,0
    dw 8,0,0x800
    dq 1
times 440-($-$$) db 0
