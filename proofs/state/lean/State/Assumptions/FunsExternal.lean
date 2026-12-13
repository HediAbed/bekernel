module

public import Aeneas
public import CoreModels
public import State.Extraction.Types

@[expose] public section

open Aeneas Aeneas.Std

def CoreModels.core.num.U64.cast_signed (x : U64) : RustM I64 :=
  RustM.ok ⟨x.bv⟩

def CoreModels.core.num.I64.cast_unsigned (x : I64) : RustM U64 :=
  RustM.ok ⟨x.bv⟩

def CoreModels.core.num.U64.wrapping_shl (x : U64) (n : U32) : RustM U64 :=
  RustM.ok ⟨x.bv <<< (n.val % 64)⟩

def CoreModels.core.num.U64.wrapping_shr (x : U64) (n : U32) : RustM U64 :=
  RustM.ok ⟨x.bv >>> (n.val % 64)⟩

def CoreModels.core.num.I64.wrapping_shr (x : I64) (n : U32) : RustM I64 :=
  RustM.ok ⟨x.bv.sshiftRight (n.val % 64)⟩
