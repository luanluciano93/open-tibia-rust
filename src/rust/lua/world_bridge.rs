//! Bridge entre Lua callbacks e GameWorld.
//!
//! Usa thread-local raw pointer para dar acesso ao GameWorld durante
//! execução de callbacks Lua. Seguro porque:
//! - GameWorld e Lua vivem na mesma thread (tick loop)
//! - Ponteiro é setado/limpo dentro de uma única chamada síncrona
//! - Nenhum acesso concorrente é possível
//!
//! ## Reentrance / aliasing safety (sessao 62 fix)
//!
//! Mesmo single-threaded, é possível chamar `with_world_mut` de dentro de
//! uma closure já passada para `with_world` (ou vice-versa) — produzindo
//! `&mut` + `&` simultâneos no mesmo `GameWorld`, que é UB em Rust.
//!
//! Para detectar isso em runtime, mantemos contadores explícitos:
//! - `shared_borrows`: número de `with_world` ativos (pode ser >1 aninhado)
//! - `mut_borrow_active`: se há um `with_world_mut` em curso
//!
//! Regras:
//! - `with_world` só entra se `mut_borrow_active == false`
//! - `with_world_mut` só entra se `mut_borrow_active == false` E `shared_borrows == 0`
//!
//! Se a regra for violada, a função retorna `None` e loga `error!` —
//! prefere abortar o callback Lua a corromper memória.

use crate::game::game::GameWorld;
use std::cell::Cell;

thread_local! {
    static WORLD_PTR: Cell<*mut GameWorld> = const { Cell::new(std::ptr::null_mut()) };
    static SHARED_BORROWS: Cell<i32> = const { Cell::new(0) };
    static MUT_BORROW_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

/// Seta o ponteiro do mundo antes de rodar callbacks Lua.
/// DEVE ser chamado com `clear_world()` após o callback.
pub fn set_world(world: &mut GameWorld) {
    WORLD_PTR.with(|ptr| ptr.set(world as *mut GameWorld));
}

/// Limpa o ponteiro após callbacks.
pub fn clear_world() {
    WORLD_PTR.with(|ptr| ptr.set(std::ptr::null_mut()));
}

/// Executa uma closure com acesso imutável ao GameWorld.
///
/// Retorna `None` se:
/// - não houver mundo disponível (fora de callback), OU
/// - já existe um `with_world_mut` ativo (reentrance violadora detectada).
pub fn with_world<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&GameWorld) -> R,
{
    WORLD_PTR.with(|ptr| {
        let p = ptr.get();
        if p.is_null() {
            return None;
        }
        if MUT_BORROW_ACTIVE.with(|m| m.get()) {
            tracing::error!(
                "world_bridge: with_world() called while with_world_mut() is active — \
                 reentrance violation, returning None to avoid aliasing UB"
            );
            return None;
        }
        SHARED_BORROWS.with(|c| c.set(c.get() + 1));
        // SAFETY: ptr é válido (set_world/clear_world em volta), e nenhum
        // borrow exclusivo existe (checado acima). Múltiplos shared borrows
        // aninhados são OK (& é Copy).
        let result = f(unsafe { &*p });
        SHARED_BORROWS.with(|c| c.set(c.get() - 1));
        Some(result)
    })
}

/// Executa uma closure com acesso mutável ao GameWorld.
///
/// Retorna `None` se:
/// - não houver mundo disponível, OU
/// - já existe outro `with_world` ou `with_world_mut` ativo
///   (reentrance violadora detectada — evita `&mut` + `&` ou `&mut` + `&mut`).
pub fn with_world_mut<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut GameWorld) -> R,
{
    WORLD_PTR.with(|ptr| {
        let p = ptr.get();
        if p.is_null() {
            return None;
        }
        if MUT_BORROW_ACTIVE.with(|m| m.get()) {
            tracing::error!(
                "world_bridge: with_world_mut() called while another with_world_mut() \
                 is active — reentrance violation, returning None to avoid aliasing UB"
            );
            return None;
        }
        if SHARED_BORROWS.with(|c| c.get()) > 0 {
            tracing::error!(
                "world_bridge: with_world_mut() called while with_world() is active \
                 (shared borrows > 0) — reentrance violation, returning None to avoid \
                 aliasing UB"
            );
            return None;
        }
        MUT_BORROW_ACTIVE.with(|m| m.set(true));
        // SAFETY: ptr é válido (set_world/clear_world em volta), e nenhum
        // outro borrow (shared ou exclusivo) existe (checado acima).
        let result = f(unsafe { &mut *p });
        MUT_BORROW_ACTIVE.with(|m| m.set(false));
        Some(result)
    })
}

#[cfg(test)]
mod tests {
    //! Reentrance detection tests.
    //!
    //! These tests do not need a real GameWorld — they only verify the borrow
    //! tracker. We use a fake non-null pointer; the closures inside never
    //! dereference the world (or use `std::mem::forget` patterns) so the test
    //! is sound.
    //!
    //! NOTE: tests must run serially because they share the thread-local. We
    //! always reset state at the start of each test.
    use super::*;

    fn reset_state() {
        WORLD_PTR.with(|p| p.set(std::ptr::null_mut()));
        SHARED_BORROWS.with(|c| c.set(0));
        MUT_BORROW_ACTIVE.with(|m| m.set(false));
    }

    /// Helper: install a fake non-null pointer without dereferencing it.
    /// Closures in these tests must NOT actually read from the world.
    fn install_fake_ptr() {
        // We use a dangling but non-null pointer. The reentrance tests must
        // never dereference it. We rely on the fact that the borrow tracker
        // checks happen BEFORE the unsafe deref.
        let fake = 0xDEAD_BEEFusize as *mut GameWorld;
        WORLD_PTR.with(|p| p.set(fake));
    }

    #[test]
    fn returns_none_when_no_world() {
        reset_state();
        let r: Option<u32> = with_world(|_| 42);
        assert!(r.is_none());
        let r: Option<u32> = with_world_mut(|_| 42);
        assert!(r.is_none());
    }

    #[test]
    fn mut_borrow_blocked_by_active_shared_borrow() {
        reset_state();
        install_fake_ptr();
        // Simulate: an outer with_world is in flight (counter=1). Call
        // with_world_mut → must return None (the closure is NEVER invoked,
        // so the fake pointer is never dereferenced).
        SHARED_BORROWS.with(|c| c.set(1));
        let mut closure_invoked = false;
        let r: Option<u32> = with_world_mut(|_w| {
            closure_invoked = true;
            42
        });
        assert!(
            r.is_none(),
            "with_world_mut must return None while shared borrow active"
        );
        assert!(
            !closure_invoked,
            "closure must NOT run when reentrance is detected"
        );
        // Counter must remain unchanged.
        assert_eq!(SHARED_BORROWS.with(|c| c.get()), 1);
        assert!(!MUT_BORROW_ACTIVE.with(|m| m.get()));
        reset_state();
    }

    #[test]
    fn shared_borrow_blocked_by_active_mut_borrow() {
        reset_state();
        install_fake_ptr();
        MUT_BORROW_ACTIVE.with(|m| m.set(true));
        let mut closure_invoked = false;
        let r: Option<u32> = with_world(|_w| {
            closure_invoked = true;
            42
        });
        assert!(
            r.is_none(),
            "with_world must return None while mut borrow active"
        );
        assert!(
            !closure_invoked,
            "closure must NOT run when reentrance is detected"
        );
        assert!(MUT_BORROW_ACTIVE.with(|m| m.get()));
        assert_eq!(SHARED_BORROWS.with(|c| c.get()), 0);
        reset_state();
    }

    #[test]
    fn mut_borrow_blocked_by_active_mut_borrow() {
        reset_state();
        install_fake_ptr();
        MUT_BORROW_ACTIVE.with(|m| m.set(true));
        let mut closure_invoked = false;
        let r: Option<u32> = with_world_mut(|_w| {
            closure_invoked = true;
            42
        });
        assert!(r.is_none(), "nested with_world_mut must return None");
        assert!(
            !closure_invoked,
            "closure must NOT run when reentrance is detected"
        );
        assert!(MUT_BORROW_ACTIVE.with(|m| m.get()));
        reset_state();
    }
}
