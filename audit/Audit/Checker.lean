import Assay
import Cljsound.Soundness

open Cljsound Plausible

private def checkedEq :
    (left right : List (Verdict × List Finding)) → Decidable (left = right)
  | [], [] => isTrue rfl
  | _ :: _, [] => isFalse (by simp)
  | [], _ :: _ => isFalse (by simp)
  | l :: ls, r :: rs =>
    match decEq l r, checkedEq ls rs with
    | isTrue h, isTrue ht => isTrue (by rw [h, ht])
    | isFalse h, _ => isFalse fun eq => h (List.cons.inj eq).1
    | _, isFalse ht => isFalse fun eq => ht (List.cons.inj eq).2

local instance : DecidableEq (List (Verdict × List Finding)) := checkedEq

private def genExpr : Nat → Gen CoreExpr
  | 0 => Gen.elements [.nil, .int64 7, .str "7", .kw "n", .bool false, .var 0,
      .unchecked "unsupported"] (by decide)
  | fuel + 1 => do
    let a ← genExpr fuel
    let b ← genExpr fuel
    let c ← genExpr fuel
    Gen.elements [a, .at ⟨0, 2⟩ a, .inc a, .someQ a, .ifE a b c,
      .get a b c, .entry "n" a .emptyMap, .letE ⟨1, 2⟩ a b,
      .seq a b, .wrongArity "inc" 2] (by simp)

instance : Arbitrary CoreExpr where
  arbitrary := genExpr 2

instance : Shrinkable CoreExpr where
  shrink
    | .at _ a | .inc a | .someQ a => [a]
    | .ifE a b c | .get a b c => [a, b, c]
    | .entry _ a b | .letE _ a b | .seq a b => [a, b]
    | _ => []

private def genTy : Nat → Gen Ty
  | 0 => Gen.elements [.never, .nil, .bool, .int64, .str, .kw, .kwLit "n", .hmapNil] (by decide)
  | fuel + 1 => do
    let a ← genTy fuel
    let b ← genTy fuel
    Gen.elements [a, b, .union a b, .hmapCons "n" a .hmapNil] (by simp)

instance : Arbitrary Finding where
  arbitrary := do
    let start : Nat ← Gen.choose Nat 0 12 (by decide)
    let width : Nat ← Gen.choose Nat 0 8 (by decide)
    let ty ← genTy 2
    let someFlag ← Gen.elements [true, false] (by decide)
    return ⟨⟨start.toUInt64, (start + width).toUInt64⟩, .accepted ty, someFlag, !someFlag⟩

instance : Shrinkable Finding where
  shrink f := if f.span.start = 0 then [] else [{ f with span.start := 0 }]

#assay checkModule using checkModule_agrees_with_checkExpr checkModule_cons
#assay hoverAt using hoverAt_nil hoverAt_cons
