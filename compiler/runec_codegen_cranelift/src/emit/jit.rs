use std::time::{Duration, Instant};

use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings;
use cranelift_jit::{JITBuilder, JITModule};
use runec_mir::{MirModule, MirTy};
use runec_source::span::Span;

use crate::diagnostics::{backend, error, messages};
use crate::lowering::CompiledModule;
use crate::{CodegenOptions, CodegenResult, CraneliftLowerer};

#[derive(Debug, Copy, Clone)]
pub struct JitTimings {
    pub codegen: Duration,
    pub finalization: Duration,
    pub execution: Duration,
}

/// Finalizes shared Cranelift IR in memory and invokes its entry point.
pub struct JitBackend {
    module: JITModule,
    diagnostic_span: Span,
}

impl JitBackend {
    pub fn new(
        symbols: impl IntoIterator<Item = (&'static str, *const u8)>,
        diagnostic_span: Span,
    ) -> CodegenResult<Self> {
        let mut builder = JITBuilder::with_isa(
            native_isa(diagnostic_span)?,
            cranelift_module::default_libcall_names(),
        );
        for (name, address) in symbols {
            builder.symbol(name, address);
        }
        Ok(Self { module: JITModule::new(builder), diagnostic_span })
    }

    pub fn run(&mut self, mir: &MirModule<'_>) -> CodegenResult<()> {
        let compiled = self.compile(mir)?;
        let entry = self.finalize(mir, compiled)?;
        Self::execute(entry);
        Ok(())
    }

    pub fn run_benchmarked(&mut self, mir: &MirModule<'_>) -> CodegenResult<JitTimings> {
        let started = Instant::now();
        let compiled = self.compile(mir)?;
        let codegen = started.elapsed();

        let started = Instant::now();
        let entry = self.finalize(mir, compiled)?;
        let finalization = started.elapsed();

        let started = Instant::now();
        Self::execute(entry);
        let execution = started.elapsed();

        Ok(JitTimings { codegen, finalization, execution })
    }

    fn compile(&mut self, mir: &MirModule<'_>) -> CodegenResult<CompiledModule> {
        CraneliftLowerer::new(CodegenOptions::jit()).compile(
            &mut self.module,
            mir,
            self.diagnostic_span,
        )
    }

    fn finalize(
        &mut self,
        mir: &MirModule<'_>,
        compiled: CompiledModule,
    ) -> CodegenResult<unsafe extern "C" fn()> {
        self.module.finalize_definitions().map_err(|error| backend(error, self.diagnostic_span))?;
        let function = mir.function(compiled.entry);
        if !function.params.is_empty() || function.ret_ty != MirTy::Unit {
            let function_id = format!("{:?}", compiled.entry);
            return Err(error(
                messages::UNSUPPORTED_FUNCTION,
                &[("function", &function_id)],
                function.span,
            ));
        }
        let address = self.module.get_finalized_function(compiled.entry_func);
        // SAFETY: the entry signature is checked above and finalized by JITModule.
        Ok(unsafe { std::mem::transmute::<*const u8, unsafe extern "C" fn()>(address) })
    }

    fn execute(entry: unsafe extern "C" fn()) {
        // SAFETY: finalize verifies that entry has the supported main
        // signature before converting and returning its address.
        unsafe { entry() };
    }
}

fn native_isa(diagnostic_span: Span) -> CodegenResult<OwnedTargetIsa> {
    cranelift_native::builder()
        .map_err(|error| backend(error.to_string(), diagnostic_span))?
        .finish(settings::Flags::new(settings::builder()))
        .map_err(|error| backend(error, diagnostic_span))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use runec_abi::RUNTIME_PRINTLN;
    use runec_hir::ids::HirId;
    use runec_mir::{
        MirBlock, MirCallee, MirConstant, MirFunction, MirModule, MirOperand, MirPlace, MirRvalue,
        MirStmt, MirTerminator, MirTy,
    };
    use runec_source::byte_pos::BytePos;
    use runec_source::source_map::SourceId;
    use runec_source::span::Span;

    use super::JitBackend;

    static CALLED: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn test_println(ptr: *const u8, len: usize) {
        // SAFETY: the generated call passes the pointer and length of the
        // live string constant stored in hello_module.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert_eq!(bytes, b"Hello, World!");
        CALLED.store(true, Ordering::SeqCst);
    }
    fn span() -> Span {
        Span::new(BytePos::from_usize(0), BytePos::from_usize(1), SourceId::from_usize(0))
    }
    fn hello_module() -> MirModule<'static> {
        let mut module = MirModule::new();
        let hello = module.push_constant(MirConstant::Str("Hello, World!".into()));
        let mut main = MirFunction::new(HirId::from_usize(0), "main", MirTy::Unit, span(), span());
        let result = main.push_local(None, MirTy::Unit, span());
        let mut entry = MirBlock::new(MirTerminator::Return(None));
        entry.stmts.push(MirStmt::Assign {
            dst: MirPlace::new(result),
            rhs: MirRvalue::Call {
                callee: MirCallee::Runtime(RUNTIME_PRINTLN),
                args: Box::new([MirOperand::Constant(hello)]),
            },
            span: span(),
        });
        main.entry = main.push_block(entry);
        let main = module.push_function(main);
        module.entry = Some(main);
        module
    }

    fn conditional_module(condition: bool) -> MirModule<'static> {
        let mut module = MirModule::new();
        let message = module.push_constant(MirConstant::Str("Hello, World!".into()));
        let mut main = MirFunction::new(HirId::from_usize(0), "main", MirTy::Unit, span(), span());
        let result = main.push_local(None, MirTy::Unit, span());
        let entry = main.push_block(MirBlock::new(MirTerminator::Return(None)));

        let mut then_block = MirBlock::new(MirTerminator::Return(None));
        then_block.stmts.push(MirStmt::Assign {
            dst: MirPlace::new(result),
            rhs: MirRvalue::Call {
                callee: MirCallee::Runtime(RUNTIME_PRINTLN),
                args: Box::new([MirOperand::Constant(message)]),
            },
            span: span(),
        });
        let then_block = main.push_block(then_block);
        let else_block = main.push_block(MirBlock::new(MirTerminator::Return(None)));
        let join_block = main.push_block(MirBlock::new(MirTerminator::Return(None)));

        main.blocks[entry.to_usize()].terminator = MirTerminator::Branch {
            condition: MirOperand::Immediate(runec_mir::MirImmediate::Bool(condition)),
            then_block,
            else_block,
        };
        main.blocks[then_block.to_usize()].terminator = MirTerminator::Goto(join_block);
        main.blocks[else_block.to_usize()].terminator = MirTerminator::Goto(join_block);
        main.entry = entry;
        let main = module.push_function(main);
        module.entry = Some(main);
        module
    }
    #[test]
    fn executes_shared_lowering() {
        CALLED.store(false, Ordering::SeqCst);
        let mut backend =
            JitBackend::new([("__runeway_println", test_println as *const u8)], span()).unwrap();
        backend.run(&hello_module()).unwrap();
        assert!(CALLED.load(Ordering::SeqCst));
    }

    #[test]
    fn executes_conditional_control_flow() {
        CALLED.store(false, Ordering::SeqCst);
        let mut backend =
            JitBackend::new([("__runeway_println", test_println as *const u8)], span()).unwrap();

        backend.run(&conditional_module(true)).unwrap();

        assert!(CALLED.load(Ordering::SeqCst));
    }

    #[test]
    fn skips_true_branch_when_condition_is_false() {
        CALLED.store(false, Ordering::SeqCst);
        let mut backend =
            JitBackend::new([("__runeway_println", test_println as *const u8)], span()).unwrap();

        backend.run(&conditional_module(false)).unwrap();

        assert!(!CALLED.load(Ordering::SeqCst));
    }

    #[test]
    fn measures_jit_stages() {
        CALLED.store(false, Ordering::SeqCst);
        let mut backend =
            JitBackend::new([("__runeway_println", test_println as *const u8)], span()).unwrap();
        let timings = backend.run_benchmarked(&hello_module()).unwrap();
        assert!(CALLED.load(Ordering::SeqCst));
        assert!(timings.codegen + timings.finalization + timings.execution > Default::default());
    }
}
