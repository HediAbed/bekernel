import Hax
import Mathlib.Tactic.IntervalCases
import Std.Tactic.BVDecide
import State.Verification.Models

open Aeneas Aeneas.Std Std.Do
open kwemu_state

theorem shift_pair_is_sign_extension (x : BitVec 64) (w : Nat) (h1 : 1 ≤ w) (h2 : w ≤ 64) :
    (x <<< (64 - w)).sshiftRight (64 - w) = (x.setWidth w).signExtend 64 := by
  interval_cases w <;> bv_decide

theorem complement_shift (r width : U32) (h : r.bv = 64#32 - width.bv)
    (h1 : 1 ≤ width.val) (h2 : width.val ≤ 64) : r.val % 64 = 64 - width.val := by
  have hv := congrArg BitVec.toNat h
  simp [BitVec.toNat_sub] at hv
  omega

theorem sign_extend_spec (value : U64) (width : U32)
    (h1 : 1 ≤ width.val) (h2 : width.val ≤ 64) :
    ⦃ ⌜ True ⌝ ⦄
    field.sign_extend value width
    ⦃ ⇓ r => ⌜ r.bv = (value.bv.setWidth width.val).signExtend 64 ⌝ ⦄ := by
  unfold field.sign_extend
  hax_mvcgen
  all_goals (unfold field.DOUBLE_WORD_BITS at *)
  all_goals (have e := complement_shift _ width (by assumption) h1 h2
             grind [shift_pair_is_sign_extension])

theorem rotate_right_core (element : BitVec 64) (rotation : Nat) (h1 : 1 ≤ rotation) (h2 : rotation < 64) :
    (element >>> rotation ||| element <<< (64 - rotation)) &&& BitVec.allOnes 64 = element.rotateRight rotation := by
  interval_cases rotation <;> bv_decide

theorem rotate_right_64 (element : U64) (rotation : U32) (h : rotation.val < 64) :
    ⦃ ⌜ True ⌝ ⦄
    operand.rotate_element element rotation 64#u32
    ⦃ ⇓ r => ⌜ r.bv = element.bv.rotateRight rotation.val ⌝ ⦄ := by
  unfold operand.rotate_element field.ones
  hax_mvcgen
  all_goals (try unfold field.DOUBLE_WORD_BITS at *)
  all_goals (try simp_all [UScalar.bv_and, UScalar.bv_or])
  all_goals first
    | omega
    | (simp [BitVec.rotateRight, BitVec.rotateRightAux]; done)
    | (have core := rotate_right_core element.bv rotation.val (by omega) (by omega)
       rw [← core]
       have e := complement_shift _ rotation (by assumption) (by omega) (by omega)
       have m : rotation.val % 64 = rotation.val := Nat.mod_eq_of_lt (by omega)
       simp only [m, e]
       congr 1)
