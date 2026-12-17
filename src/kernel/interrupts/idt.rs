use crate::kernel::memory::paging::kpti;
use crate::kernel::user::fault;
use crate::kernel::utils::sync::SpinMutex;
use super::dispatch;
use super::exceptions;
use core::cell::UnsafeCell;
use x86_64::instructions::interrupts::without_interrupts;
use x86_64::instructions::tables::sidt;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

static IDT: SpinMutex<UnsafeCell<Option<InterruptDescriptorTable>>> =
    SpinMutex::new(UnsafeCell::new(None));

macro_rules! fatal_entry {
    ($table:ident.$field:ident, $name:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame) {
            let _ = kpti::enter_from();
            exceptions::fatal(frame, $name, None)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

macro_rules! fatal_entry_diverging {
    ($table:ident.$field:ident, $name:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame) -> ! {
            let _ = kpti::enter_from();
            exceptions::fatal(frame, $name, None)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

macro_rules! trap_entry {
    ($table:ident.$field:ident, $kind:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame) {
            let _ = kpti::enter_from();
            exceptions::trap(frame, $kind, None, 0)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

macro_rules! trap_entry_code {
    ($table:ident.$field:ident, $kind:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame, code: u64) {
            let _ = kpti::enter_from();
            exceptions::trap(frame, $kind, Some(code), 0)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

pub fn table_range() -> (u64, usize) {
    let pointer = sidt();
    (pointer.base.as_u64(), pointer.limit as usize + 1)
}

pub fn init() {
    let mut table = InterruptDescriptorTable::new();

    table.breakpoint.set_handler_fn(exceptions::breakpoint_handler);
    table.debug.set_handler_fn(exceptions::debug_handler);
    table.page_fault.set_handler_fn(exceptions::page_fault_handler);

    trap_entry!(table.divide_error, fault::KIND_DIVIDE_ERROR);
    unsafe {
        fatal_entry!(table.non_maskable_interrupt, exceptions::EXC_NMI)
            .set_stack_index(super::gdt::IST_NMI);
        fatal_entry_diverging!(table.machine_check, exceptions::EXC_MACHINE_CHECK)
            .set_stack_index(super::gdt::IST_MACHINE_CHECK);
    }
    trap_entry!(table.overflow, fault::KIND_OVERFLOW);
    trap_entry!(table.bound_range_exceeded, fault::KIND_BOUND_RANGE);
    trap_entry!(table.invalid_opcode, fault::KIND_INVALID_OPCODE);
    trap_entry!(table.device_not_available, fault::KIND_DEVICE_NOT_AVAILABLE);
    trap_entry!(table.x87_floating_point, fault::KIND_X87_FPE);
    trap_entry!(table.simd_floating_point, fault::KIND_SIMD_FPE);
    trap_entry!(table.virtualization, fault::KIND_VIRTUALIZATION);
    trap_entry!(table.hv_injection_exception, fault::KIND_HV_INJECTION);

    trap_entry_code!(table.invalid_tss, fault::KIND_INVALID_TSS);
    trap_entry_code!(table.segment_not_present, fault::KIND_SEGMENT_NOT_PRESENT);
    trap_entry_code!(table.stack_segment_fault, fault::KIND_STACK_SEGMENT_FAULT);
    trap_entry_code!(table.general_protection_fault, fault::KIND_GENERAL_PROTECTION);
    trap_entry_code!(table.alignment_check, fault::KIND_ALIGNMENT_CHECK);
    trap_entry_code!(table.cp_protection_exception, fault::KIND_CP_PROTECTION);
    trap_entry_code!(table.vmm_communication_exception, fault::KIND_VMM_COMMUNICATION);
    trap_entry_code!(table.security_exception, fault::KIND_SECURITY_EXCEPTION);

    unsafe {
        table.double_fault
            .set_handler_fn(exceptions::double_fault_handler)
            .set_stack_index(super::gdt::IST_DOUBLE_FAULT);
    }

    super::dispatch::wire(&mut table);
    crate::kernel::user::syscall::install(&mut table);

    unsafe {
        *IDT.lock().get() = Some(table);
    }

    let _ = load();
}

pub fn load() -> bool {
    let guard = IDT.lock();
    match unsafe { (*guard.get()).as_ref() } {
        Some(table) => {
            table.load();
            true
        }
        None => false,
    }
}

pub fn install(vector: usize) {
    without_interrupts(|| {
        let guard = IDT.lock();
        if let Some(loaded) = unsafe { (*guard.get()).as_mut() } {
            dispatch::apply(vector, loaded);
        }
    });
}
