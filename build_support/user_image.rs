const EHDR_SIZE: usize = 64;
const PHDR_SIZE: usize = 56;
const PHDR_COUNT: usize = 4;
const CODE_OFFSET: usize = EHDR_SIZE + PHDR_SIZE * PHDR_COUNT;

const DATA_OFFSET: u64 = 0x1000;
const MESSAGE: &[u8] = b"hello from ring 3\n";
const ECHO: &[u8] = b"echo: ";
const MESSAGE_OFFSET: u64 = DATA_OFFSET;
const ECHO_OFFSET: u64 = MESSAGE_OFFSET + MESSAGE.len() as u64;
const BUFFER_OFFSET: u64 = ECHO_OFFSET + ECHO.len() as u64;
const BUFFER_SIZE: u64 = 64;
const NUL_PATH: &[u8] = b"bad\0path";
const CTRL_PATH: &[u8] = b"bad\npath";
const NUL_PATH_OFFSET: u64 = BUFFER_OFFSET + BUFFER_SIZE;
const CTRL_PATH_OFFSET: u64 = NUL_PATH_OFFSET + NUL_PATH.len() as u64;
const DATA_FILESZ: u64 = CTRL_PATH_OFFSET + CTRL_PATH.len() as u64 - DATA_OFFSET;
const DATA_MEMSZ: u64 = DATA_FILESZ + 8;

const META_OFFSET: u64 = 0x2000;
const META_SIZE: u64 = 0x100;
const RELA_OFFSET: u64 = META_OFFSET + 8;
const DYNAMIC_OFFSET: u64 = META_OFFSET + 0x20;
const DYNAMIC_SIZE: u64 = 64;
const IMAGE_SIZE: usize = (META_OFFSET + META_SIZE) as usize;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;

const R_X86_64_RELATIVE: u32 = 8;

const DT_NULL: i64 = 0;
const DT_RELA: i64 = 7;
const DT_RELASZ: i64 = 8;
const DT_RELAENT: i64 = 9;

const SYS_READ: u32 = 0;
const SYS_WRITE: u32 = 1;
const SYS_EXIT: u32 = 2;
const SYS_OPEN: u32 = 5;
const SYS_MMAP: u32 = 7;
const EXIT_OK: u32 = 0x600d;
const EFAULT_ERRNO: u32 = 0xFFFF_FFF2;
const EINVAL_ERRNO: u32 = 0xFFFF_FFEA;
const PROT_READ: u32 = 1;
const PROT_WRITE: u32 = 2;
const PROT_EXEC: u32 = 4;
const KERNEL_PTR: u64 = 0xFFFF_8000_0000_0000;
const UNMAPPED_PTR: u64 = 0x0000_1000_0000_0000;

pub fn smoke_elf() -> Vec<u8> {
    let code = code_bytes();
    let code_end = CODE_OFFSET as u64 + code.len() as u64;
    let mut image = vec![0u8; IMAGE_SIZE];

    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2;
    image[5] = 1;
    image[6] = 1;
    put_u16(&mut image, 16, ET_DYN);
    put_u16(&mut image, 18, EM_X86_64);
    put_u32(&mut image, 20, 1);
    put_u64(&mut image, 24, CODE_OFFSET as u64);
    put_u64(&mut image, 32, EHDR_SIZE as u64);
    put_u16(&mut image, 52, EHDR_SIZE as u16);
    put_u16(&mut image, 54, PHDR_SIZE as u16);
    put_u16(&mut image, 56, PHDR_COUNT as u16);

    put_header(
        &mut image,
        0,
        PT_LOAD,
        PF_R | PF_X,
        0,
        0,
        code_end,
        code_end,
        0x1000,
    );
    put_header(
        &mut image,
        1,
        PT_LOAD,
        PF_R | PF_W,
        DATA_OFFSET,
        DATA_OFFSET,
        DATA_FILESZ,
        DATA_MEMSZ,
        0x1000,
    );
    put_header(
        &mut image,
        2,
        PT_LOAD,
        PF_R,
        META_OFFSET,
        META_OFFSET,
        META_SIZE,
        META_SIZE,
        0x1000,
    );
    put_header(
        &mut image,
        3,
        PT_DYNAMIC,
        PF_R,
        DYNAMIC_OFFSET,
        DYNAMIC_OFFSET,
        DYNAMIC_SIZE,
        DYNAMIC_SIZE,
        8,
    );

    image[CODE_OFFSET..CODE_OFFSET + code.len()].copy_from_slice(&code);
    image[MESSAGE_OFFSET as usize..MESSAGE_OFFSET as usize + MESSAGE.len()]
        .copy_from_slice(MESSAGE);
    image[ECHO_OFFSET as usize..ECHO_OFFSET as usize + ECHO.len()].copy_from_slice(ECHO);
    image[NUL_PATH_OFFSET as usize..NUL_PATH_OFFSET as usize + NUL_PATH.len()]
        .copy_from_slice(NUL_PATH);
    image[CTRL_PATH_OFFSET as usize..CTRL_PATH_OFFSET as usize + CTRL_PATH.len()]
        .copy_from_slice(CTRL_PATH);

    put_u64(&mut image, RELA_OFFSET as usize, META_OFFSET);
    put_u64(
        &mut image,
        RELA_OFFSET as usize + 8,
        R_X86_64_RELATIVE as u64,
    );
    put_u64(&mut image, RELA_OFFSET as usize + 16, DATA_OFFSET);

    put_u64(&mut image, DYNAMIC_OFFSET as usize, DT_RELA as u64);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 8, RELA_OFFSET);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 16, DT_RELASZ as u64);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 24, 24);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 32, DT_RELAENT as u64);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 40, 24);
    put_u64(&mut image, DYNAMIC_OFFSET as usize + 48, DT_NULL as u64);

    image
}

pub fn fault_elf() -> Vec<u8> {
    let code = fault_code();
    let code_offset = EHDR_SIZE + PHDR_SIZE;
    let code_end = code_offset as u64 + code.len() as u64;
    let mut image = vec![0u8; code_end as usize];

    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2;
    image[5] = 1;
    image[6] = 1;
    put_u16(&mut image, 16, ET_DYN);
    put_u16(&mut image, 18, EM_X86_64);
    put_u32(&mut image, 20, 1);
    put_u64(&mut image, 24, code_offset as u64);
    put_u64(&mut image, 32, EHDR_SIZE as u64);
    put_u16(&mut image, 52, EHDR_SIZE as u16);
    put_u16(&mut image, 54, PHDR_SIZE as u16);
    put_u16(&mut image, 56, 1);

    put_header(
        &mut image,
        0,
        PT_LOAD,
        PF_R | PF_X,
        0,
        0,
        code_end,
        code_end,
        0x1000,
    );

    image[code_offset..code_offset + code.len()].copy_from_slice(&code);
    image
}

fn fault_code() -> Vec<u8> {
    vec![0x0F, 0x0B, 0xEB, 0xFE]
}

fn code_bytes() -> Vec<u8> {
    let mut code = Vec::new();

    bad_write(&mut code, KERNEL_PTR, 0xBAD1);
    bad_read(&mut code, KERNEL_PTR, 0xBAD2);
    bad_write(&mut code, UNMAPPED_PTR, 0xBAD3);
    bad_read(&mut code, UNMAPPED_PTR, 0xBAD4);
    bad_write(&mut code, u64::MAX, 0xBAD5);

    rwx_mmap(&mut code, 0xBAD7);

    bad_path(&mut code, NUL_PATH_OFFSET, NUL_PATH.len(), 0xBAD8);
    bad_path(&mut code, CTRL_PATH_OFFSET, CTRL_PATH.len(), 0xBAD9);

    mov_eax(&mut code, SYS_READ);
    xor_edi(&mut code);
    lea_rsi_rip(&mut code);
    mov_edx(&mut code, 8);
    syscall(&mut code);
    expect_efault(&mut code, 0xBAD6);

    mov_eax(&mut code, SYS_WRITE);
    mov_edi(&mut code, 1);
    lea_rsi(&mut code, MESSAGE_OFFSET);
    mov_edx(&mut code, MESSAGE.len() as u32);
    syscall(&mut code);

    mov_eax(&mut code, SYS_READ);
    xor_edi(&mut code);
    lea_rsi(&mut code, BUFFER_OFFSET);
    mov_edx(&mut code, BUFFER_SIZE as u32);
    syscall(&mut code);

    code.extend_from_slice(&[0x49, 0x89, 0xC4]);
    code.extend_from_slice(&[0x48, 0x85, 0xC0]);
    let skip = code.len();
    code.extend_from_slice(&[0x7E, 0x00]);

    mov_eax(&mut code, SYS_WRITE);
    mov_edi(&mut code, 1);
    lea_rsi(&mut code, ECHO_OFFSET);
    mov_edx(&mut code, ECHO.len() as u32);
    syscall(&mut code);

    mov_eax(&mut code, SYS_WRITE);
    mov_edi(&mut code, 1);
    lea_rsi(&mut code, BUFFER_OFFSET);
    mov_rdx_r12(&mut code);
    syscall(&mut code);

    let target = code.len();
    code[skip + 1] = (target as i32 - (skip as i32 + 2)) as i8 as u8;

    set_xmm(&mut code, 0, 0x1122_3344_5566_7788);
    mov_eax(&mut code, SYS_WRITE);
    mov_edi(&mut code, 1);
    lea_rsi(&mut code, ECHO_OFFSET);
    mov_edx(&mut code, 1);
    syscall(&mut code);
    read_xmm(&mut code, 0);
    expect_xmm_match(&mut code, 0xBADA);

    set_xmm(&mut code, 1, 0x8899_AABB_CCDD_EEFF);
    mov_ecx(&mut code, 0x0200_0000);
    code.extend_from_slice(&[0xE2, 0xFE]);
    read_xmm(&mut code, 1);
    expect_xmm_match(&mut code, 0xBADB);

    mov_eax(&mut code, SYS_EXIT);
    mov_edi(&mut code, EXIT_OK);
    syscall(&mut code);
    code.extend_from_slice(&[0xEB, 0xFE]);

    code
}

fn bad_write(code: &mut Vec<u8>, pointer: u64, fail: u32) {
    mov_eax(code, SYS_WRITE);
    mov_edi(code, 1);
    mov_rsi_imm64(code, pointer);
    mov_edx(code, 8);
    syscall(code);
    expect_efault(code, fail);
}

fn bad_read(code: &mut Vec<u8>, pointer: u64, fail: u32) {
    mov_eax(code, SYS_READ);
    xor_edi(code);
    mov_rsi_imm64(code, pointer);
    mov_edx(code, 8);
    syscall(code);
    expect_efault(code, fail);
}

fn expect_efault(code: &mut Vec<u8>, fail: u32) {
    expect_errno(code, EFAULT_ERRNO, fail);
}

fn rwx_mmap(code: &mut Vec<u8>, fail: u32) {
    mov_eax(code, SYS_MMAP);
    xor_edi(code);
    mov_esi(code, 4096);
    mov_edx(code, PROT_READ | PROT_WRITE | PROT_EXEC);
    syscall(code);
    expect_errno(code, EINVAL_ERRNO, fail);
}

fn bad_path(code: &mut Vec<u8>, pointer: u64, len: usize, fail: u32) {
    mov_eax(code, SYS_OPEN);
    lea_rdi(code, pointer);
    mov_esi(code, len as u32);
    mov_edx(code, 0);
    syscall(code);
    expect_errno(code, EINVAL_ERRNO, fail);
}

fn expect_errno(code: &mut Vec<u8>, expected: u32, fail: u32) {
    code.extend_from_slice(&[0x48, 0x3D]);
    code.extend_from_slice(&expected.to_le_bytes());
    code.extend_from_slice(&[0x74, 0x0E]);
    mov_edi(code, fail);
    mov_eax(code, SYS_EXIT);
    syscall(code);
    code.extend_from_slice(&[0xEB, 0xFE]);
}

fn set_xmm(code: &mut Vec<u8>, register: u8, value: u64) {
    code.extend_from_slice(&[0x48, 0xB8]);
    code.extend_from_slice(&value.to_le_bytes());
    code.extend_from_slice(&[0x48, 0x89, 0xC3]);
    code.extend_from_slice(&[0x66, 0x48, 0x0F, 0x6E, 0xC0 | (register << 3)]);
}

fn read_xmm(code: &mut Vec<u8>, register: u8) {
    code.extend_from_slice(&[0x66, 0x48, 0x0F, 0x7E, 0xC1 | (register << 3)]);
}

fn expect_xmm_match(code: &mut Vec<u8>, fail: u32) {
    code.extend_from_slice(&[0x48, 0x39, 0xD9]);
    code.extend_from_slice(&[0x74, 0x0E]);
    mov_edi(code, fail);
    mov_eax(code, SYS_EXIT);
    syscall(code);
    code.extend_from_slice(&[0xEB, 0xFE]);
}

fn mov_rsi_imm64(code: &mut Vec<u8>, value: u64) {
    code.extend_from_slice(&[0x48, 0xBE]);
    code.extend_from_slice(&value.to_le_bytes());
}

fn lea_rsi_rip(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x48, 0x8D, 0x35, 0x00, 0x00, 0x00, 0x00]);
}

fn mov_eax(code: &mut Vec<u8>, value: u32) {
    code.push(0xB8);
    code.extend_from_slice(&value.to_le_bytes());
}

fn mov_ecx(code: &mut Vec<u8>, value: u32) {
    code.push(0xB9);
    code.extend_from_slice(&value.to_le_bytes());
}

fn mov_edi(code: &mut Vec<u8>, value: u32) {
    code.push(0xBF);
    code.extend_from_slice(&value.to_le_bytes());
}

fn mov_edx(code: &mut Vec<u8>, value: u32) {
    code.push(0xBA);
    code.extend_from_slice(&value.to_le_bytes());
}

fn mov_esi(code: &mut Vec<u8>, value: u32) {
    code.push(0xBE);
    code.extend_from_slice(&value.to_le_bytes());
}

fn xor_edi(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x31, 0xFF]);
}

fn lea_rsi(code: &mut Vec<u8>, target: u64) {
    lea_rip_relative(code, 0x35, target);
}

fn lea_rdi(code: &mut Vec<u8>, target: u64) {
    lea_rip_relative(code, 0x3D, target);
}

fn lea_rip_relative(code: &mut Vec<u8>, modrm: u8, target: u64) {
    code.extend_from_slice(&[0x48, 0x8D, modrm]);
    let next = CODE_OFFSET as i64 + code.len() as i64 + 4;
    let displacement = target as i64 - next;
    assert!(displacement >= i32::MIN as i64 && displacement <= i32::MAX as i64);
    code.extend_from_slice(&(displacement as i32).to_le_bytes());
}

fn mov_rdx_r12(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x4C, 0x89, 0xE2]);
}

fn syscall(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x0F, 0x05]);
}

fn put_header(
    image: &mut [u8],
    index: usize,
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
) {
    let base = EHDR_SIZE + index * PHDR_SIZE;
    put_u32(image, base, kind);
    put_u32(image, base + 4, flags);
    put_u64(image, base + 8, offset);
    put_u64(image, base + 16, vaddr);
    put_u64(image, base + 24, vaddr);
    put_u64(image, base + 32, filesz);
    put_u64(image, base + 40, memsz);
    put_u64(image, base + 48, align);
}

fn put_u16(image: &mut [u8], offset: usize, value: u16) {
    image[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(image: &mut [u8], offset: usize, value: u32) {
    image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(image: &mut [u8], offset: usize, value: u64) {
    image[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}
