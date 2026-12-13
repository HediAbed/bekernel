import Hax
import State.Extraction

open Aeneas Aeneas.Std Std.Do

@[spec]
theorem cast_signed_spec (x : U64) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.U64.cast_signed x
    ⦃ ⇓ y => ⌜ y.bv = x.bv ⌝ ⦄ := by
  unfold CoreModels.core.num.U64.cast_signed
  hax_mvcgen

@[spec]
theorem cast_unsigned_spec (x : I64) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.I64.cast_unsigned x
    ⦃ ⇓ y => ⌜ y.bv = x.bv ⌝ ⦄ := by
  unfold CoreModels.core.num.I64.cast_unsigned
  hax_mvcgen

@[spec]
theorem wrapping_shl_spec (x : U64) (n : U32) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.U64.wrapping_shl x n
    ⦃ ⇓ y => ⌜ y.bv = x.bv <<< (n.val % 64) ⌝ ⦄ := by
  unfold CoreModels.core.num.U64.wrapping_shl
  hax_mvcgen

@[spec]
theorem wrapping_shr_spec (x : U64) (n : U32) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.U64.wrapping_shr x n
    ⦃ ⇓ y => ⌜ y.bv = x.bv >>> (n.val % 64) ⌝ ⦄ := by
  unfold CoreModels.core.num.U64.wrapping_shr
  hax_mvcgen

@[spec]
theorem signed_wrapping_shr_spec (x : I64) (n : U32) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.I64.wrapping_shr x n
    ⦃ ⇓ y => ⌜ y.bv = x.bv.sshiftRight (n.val % 64) ⌝ ⦄ := by
  unfold CoreModels.core.num.I64.wrapping_shr
  hax_mvcgen

@[spec]
theorem u32_wrapping_sub_spec (x y : U32) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.U32.wrapping_sub x y
    ⦃ ⇓ r => ⌜ r.bv = x.bv - y.bv ⌝ ⦄ := by
  unfold CoreModels.core.num.U32.wrapping_sub CoreModels.rust_primitives.arithmetic.wrapping_sub_u32
  hax_mvcgen

@[spec]
theorem u64_wrapping_sub_spec (x y : U64) :
    ⦃ ⌜ True ⌝ ⦄
    CoreModels.core.num.U64.wrapping_sub x y
    ⦃ ⇓ r => ⌜ r.bv = x.bv - y.bv ⌝ ⦄ := by
  unfold CoreModels.core.num.U64.wrapping_sub CoreModels.rust_primitives.arithmetic.wrapping_sub_u64
  hax_mvcgen
