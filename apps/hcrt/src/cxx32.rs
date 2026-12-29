//! Il gestore delle funzioni in C++ a 32 bit. Ognuna ha sullo stack la sua voce nella lista delle eccezioni (`node`): prima il suo `esp`,
//! dopo lo stato in cui è, e a `node + 12` il suo `ebp`. I `catch` girano sopra lo stack di chi ha lanciato.
use crate::cxx::*;
use crate::seh::*;
use crate::*;
use core::arch::naked_asm;

/// Distrugge quello che c'è fra lo stato di adesso e `to`.
unsafe fn close(f: &Func, node: usize, to: i32) {
    let state = (node + 8) as *mut i32;
    while *state > to {
        let Some(&(next, action, ..)) = f.states.get(*state as usize) else { break };
        *state = next;
        if action != 0 { inside(action as usize, node + 12); }
    }
}
/// Riprende la funzione di `node` da `to`.
#[unsafe(naked)]
unsafe extern "C" fn resume(to: usize, node: usize) -> ! {
    naked_asm!("mov eax, [esp+4]", "mov edx, [esp+8]", "lea ebp, [edx+12]", "mov esp, [edx-4]", "jmp eax")
}

/// Un `catch` che gira, gli stati di quello che contiene, e lo `esp` della funzione prima di lui: il suo lo scrive al suo posto.
#[repr(C)]
struct Here {
    a: Active,
    inside: core::ops::RangeInclusive<i32>,
    stack: usize,
}

unsafe extern "C" fn handler(info: usize, r: *mut Record, node: usize) -> i32 {
    let f = read3(0, info, 0);
    if (*r).flags & CLOSING != 0 { close(&f, node, -1); return 1; }
    // `throw;` rilancia quella che si sta guardando.
    let mut rec = *r;
    if rec.code == CXX && rec.info[2] == 0 && !thread().catches.is_null() { rec = (*thread().catches).rec; }
    if rec.code != CXX && !f.any { return 1; }
    let state = (node + 8) as *mut i32;
    for t in f.tries.iter().filter(|t| t.low <= *state && *state <= t.high) {
        let Some(c) = t.catches.iter().find(|c| takes(c, &rec, node + 12)) else { continue };
        let (low, high, last, code) = (t.low, t.high, t.last, c.code as usize);
        RtlUnwind(node, 0, r, 0);
        close(&f, node, low);
        drop(f);
        *state = high + 1;
        // I `catch` più in basso di dove si riprende sono finiti, e quelli di questa funzione che non contengono il `try`: ne è uscita
        // questa eccezione, o un `longjmp`.
        let mut stack: usize = at(node - 4);
        loop {
            let a = thread().catches;
            if a.is_null() { break; }
            if a as usize >= stack {
                let h = &*(a as *const Here);
                if h.a.frame != node || h.inside.contains(&low) { break; }
                stack = h.stack;
            }
            top((*a).up);
            destroy(&(*a).rec, rec.info[1]);
        }
        let mut h = Here { a: Active { up: thread().catches, frame: node, state: low, rec }, inside: high + 1..=last, stack };
        top(&mut h.a);
        thread().flying -= 1;
        let to = inside(code, node + 12);
        top(h.a.up);
        destroy(&h.a.rec, 0);
        // Un `try` dentro il `catch` può averlo cambiato.
        *((node - 4) as *mut usize) = stack;
        resume(to, node);
    }
    if f.noexcept { terminate(); }
    1
}

/// Chi le chiama mette in `eax` le tabelle della funzione.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn __CxxFrameHandler3() -> i32 {
    naked_asm!("push [esp+8]", "push [esp+8]", "push eax", "call {}", "add esp, 12", "ret", sym handler)
}
macro_rules! same { ($($n:ident)*) => { $( #[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() -> i32 { naked_asm!("jmp {}", sym __CxxFrameHandler3) } )* } }
same! { __CxxFrameHandler __CxxFrameHandler2 }
