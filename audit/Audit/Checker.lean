import Leanassay
import Cljsound.Soundness
import LeanRustGen.Embed.cljsound.h80d406c60c48b139.generated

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
local instance : Inhabited Verdict := ⟨.accepted .int64⟩
local instance : Inhabited Inference := ⟨⟨.accepted .int64, [], false, false⟩⟩

private def genExpr : Nat → Gen CoreExpr
  | 0 => Gen.elements [.nil, .int64 7, .str "7", .kw "n", .bool false, .var 0, .emptyVector,
      .unchecked "unsupported"] (by decide)
  | fuel + 1 => do
    let a ← genExpr fuel
    let b ← genExpr fuel
    let c ← genExpr fuel
    let collection ← Gen.elements [CollectionOp.first, .rest, .next, .count,
      .last, .seq, .vec, .test .integer, .containsKey "n"] (by simp)
    let numeric ← Gen.elements [NumericOp.add, .sub, .mul, .lt, .le, .gt, .ge, .eq] (by simp)
    let clantic ← Gen.elements [true, false] (by decide)
    Gen.elements [a, .at ⟨0, 2⟩ a, .inc a, .someQ a, .ifE a b c,
      .get a b c, .entry "n" a .emptyMap, .letE ⟨1, 2⟩ a b,
      .seq a b, .wrongArity "inc" 2, .collection collection a,
      .numeric numeric a b, .vectorCons a .emptyVector, .conj a b, .assoc a (.kw "n") c,
      .assumeInputs [some .int64] a, .checkArg "f" .int64 a, .contractCall a,
      .assumeCall clantic ⟨0, 2⟩ a .int64 b, .destructMap a, .numericIdentity false a,
      .numericIdentity true a, .notE a, .andE a b, .orE a b] (by simp)

instance : Arbitrary CoreExpr where
  arbitrary := genExpr 2

instance : Shrinkable CoreExpr where
  shrink
    | .at _ a | .inc a | .someQ a | .notE a | .collection _ a | .assumeInputs _ a
    | .checkArg _ _ a | .contractCall a | .destructMap a | .numericIdentity _ a => [a]
    | .ifE a b c | .get a b c | .assoc a b c => [a, b, c]
    | .entry _ a b | .letE _ a b | .seq a b | .numeric _ a b | .vectorCons a b
    | .conj a b | .assumeCall _ _ a _ b | .andE a b | .orE a b => [a, b]
    | _ => []

private def genTy : Nat → Gen Ty
  | 0 => Gen.elements [.never, .nil, .bool, .int64, .str, .kw, .kwLit "n", .hmapNil, .hmapOpen]
      (by decide)
  | fuel + 1 => do
    let a ← genTy fuel
    let b ← genTy fuel
    Gen.elements [a, b, .union a b, .hmapCons "n" a .hmapNil, .hmapOpt "n" a .hmapOpen,
      .vector a, .seq a] (by simp)

instance : Arbitrary Finding where
  arbitrary := do
    let start : Nat ← Gen.choose Nat 0 12 (by decide)
    let width : Nat ← Gen.choose Nat 0 8 (by decide)
    let ty ← genTy 2
    let someFlag ← Gen.elements [true, false] (by decide)
    let clantic ← Gen.elements [true, false] (by decide)
    return ⟨⟨start.toUInt64, (start + width).toUInt64⟩, .accepted ty,
      someFlag, !someFlag, someFlag, clantic⟩

instance : Shrinkable Finding where
  shrink f := if f.span.start = 0 then [] else [{ f with span.start := 0 }]

theorem generated_checkModule_spec (exprs : List CoreExpr) :
    generated.checkModule exprs = checkModule exprs := rfl

theorem generated_hoverAt_spec (findings : List Finding) (cursor : UInt64) :
    generated.hoverAt findings cursor = hoverAt findings cursor := rfl

theorem generated_contextArg_spec (expr : CoreExpr) :
    generated.contextArg expr = contextArg expr := rfl

set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay checkModule using checkModule_agrees_with_checkExpr checkModule_cons
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay generated.checkModule using generated_checkModule_spec
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay hoverAt using hoverAt_cons hoverAt_minimal hoverAt_isSome_iff hoverAt_same_span_prefers_first
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay generated.hoverAt using generated_hoverAt_spec
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay Finding.markContract using Finding.markContract_spec

theorem infer_examples :
    (infer [] (.inc (.int64 1))).verdict = .accepted .int64 ∧
    (infer [] (.inc .nil)).verdict = .definiteTypeError "inc" (some .int64) (some .nil) ∧
    (infer [] (.inc .nil)).diagnostic = true ∧
    (infer [] (.inc .nil)).contextual = false ∧
    (infer [some .nil] (.inc (.var 0))).contextual = true ∧
    (infer [] (.at ⟨0, 3⟩ (.inc .nil))).diagnostic = false ∧
    (infer [] (.at ⟨0, 3⟩ (.inc .nil))).findings.length = 1 ∧
    (infer [] (.inc (.unchecked "u"))).verdict = .unchecked "u" ∧
    (infer [] (.inc (.inc .nil))).verdict = .unchecked "subexpression-error" ∧
    (infer [some (.union .int64 .nil)] (.inc (.var 0))).verdict =
      .possibleTypeError "inc" (some .int64) (some (.union .int64 .nil)) (some .int64) ∧
    (infer [] (.wrongArity "inc" 2)).verdict = .definiteTypeError "inc-arity:2" none none ∧
    (infer [] (.unchecked "u")).verdict = .unchecked "u" ∧
    (infer [] (.var 0)).verdict = .unchecked "external-input" ∧
    (infer [some .str] (.var 0)).verdict = .accepted .str ∧
    (infer [] (.someQ .nil)).verdict = .accepted .bool ∧
    (infer [] (.notE (.bool false))).verdict = .accepted .bool ∧
    (infer [] (.entry "n" (.int64 1) .emptyMap)).verdict =
      .accepted (.hmapCons "n" .int64 .hmapNil) ∧
    (infer [] (.entry "n" (.at ⟨0, 1⟩ (.int64 1)) (.at ⟨2, 4⟩ .emptyMap))).findings =
      [⟨⟨0, 1⟩, .accepted .int64, false, false, false, false⟩,
       ⟨⟨2, 4⟩, .accepted .hmapNil, false, false, false, false⟩] ∧
    (infer [] (.vectorCons (.int64 1) .emptyVector)).verdict = .accepted (.vector .int64) ∧
    (infer [] (.assumeInputs [some .int64] (.at ⟨0, 3⟩ (.inc (.var 0))))).findings =
      [⟨⟨0, 3⟩, .accepted .int64, false, true, true, false⟩] ∧
    (infer [] (.checkArg "f" .int64 .nil)).verdict =
      .definiteTypeError "f" (some .int64) (some .nil) ∧
    (infer [] (.checkArg "f" .int64 (.int64 1))).verdict = .accepted .int64 ∧
    (infer [some (.union .int64 .nil)] (.checkArg "f" .int64 (.var 0))).verdict =
      .possibleTypeError "f" (some .int64) (some (.union .int64 .nil)) (some .int64) ∧
    (infer [] (.contractCall (.at ⟨0, 2⟩ (.checkArg "f" .int64 .nil)))).findings =
      [⟨⟨0, 2⟩, .definiteTypeError "f" (some .int64) (some .nil), true, true, true, false⟩] ∧
    (infer [] (.assumeCall false ⟨0, 4⟩ (.at ⟨1, 2⟩ (.int64 1)) .str (.at ⟨5, 6⟩ (.var 0)))).findings =
      [⟨⟨1, 2⟩, .accepted .int64, false, false, true, false⟩,
       ⟨⟨0, 4⟩, .accepted .str, false, false, true, false⟩,
       ⟨⟨5, 6⟩, .accepted .str, false, false, true, false⟩] ∧
    (infer [] (.assumeCall true ⟨0, 4⟩ (.at ⟨1, 2⟩ (.int64 1)) .str (.at ⟨5, 6⟩ (.var 0)))).findings =
      [⟨⟨1, 2⟩, .accepted .int64, false, false, false, false⟩,
       ⟨⟨0, 4⟩, .accepted .str, false, false, false, true⟩,
       ⟨⟨5, 6⟩, .accepted .str, false, false, false, true⟩] ∧
    (infer [] (.destructMap .emptyMap)).verdict = .accepted .hmapNil ∧
    (infer [] (.destructMap (.collection .rest .nil))).verdict =
      .unchecked "seq-map-destructuring" ∧
    (infer [] (.letE ⟨1, 2⟩ (.int64 5) (.inc (.var 0)))).verdict = .accepted .int64 ∧
    (infer [] (.seq (.int64 1) (.str "s"))).verdict = .accepted .str ∧
    (infer [some (.union .nil .int64)]
      (.ifE (.someQ (.var 0)) (.inc (.var 0)) (.int64 0))).verdict = .accepted .int64 ∧
    (infer [some (.union .nil .int64)]
      (.andE (.someQ (.var 0)) (.inc (.var 0)))).verdict = .accepted (.union .int64 .bool) ∧
    (infer [some (.union .nil .int64)]
      (.orE (.var 0) (.int64 0))).verdict = .accepted .int64 ∧
    (infer [] (.get (.entry "n" (.int64 7) .emptyMap) (.kw "n") .nil)).verdict = .accepted .int64 ∧
    (infer [] (.assoc .emptyMap (.kw "n") (.int64 3))).verdict =
      .accepted (.hmapCons "n" .int64 .hmapNil) ∧
    (infer [] (.conj .emptyVector (.int64 1))).verdict = .accepted (.vector .int64) ∧
    (infer [] (.numeric .add (.int64 2) (.int64 3))).verdict = .accepted .int64 ∧
    (infer [] (.numericIdentity true .nil)).verdict = .accepted .nil := by decide

private theorem inferExamplesPass : decide (type_of% infer_examples) = true :=
  decide_eq_true infer_examples

-- Direct `#assay infer` generates over 1,000 quadratic match-arm mutants across the
-- 29-arm recursive match, exceeding CI time budgets. Instead, audit `checkExpr`
-- (`infer`'s verdict entry point) and `infer`'s verdict/finding combinators through
-- `infer_accepted_safe` and `infer_examples`.
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay checkExpr using checkExpr_accepted_safe

set_option assay.samples 40 in
set_option assay.maxSize 8 in
#assay child withType blocked Finding.markCallArgument Finding.markCallAssumption
  using infer_accepted_safe inferExamplesPass

theorem contextArg_examples :
    contextArg (.at ⟨0, 1⟩ (.var 0)) = true ∧
    contextArg (.at ⟨0, 0⟩ (.var 0)) = false ∧
    contextArg (.at ⟨0, 1⟩ (.int64 1)) = false ∧
    contextArg .nil = false ∧
    contextArg (.get .nil .nil .nil) = true ∧
    contextArg (.ifE .nil .nil .nil) = true ∧
    contextArg (.letE ⟨0, 0⟩ .nil .nil) = true ∧
    contextArg (.seq .nil (.var 0)) = true ∧
    contextArg (.collection .first (.var 0)) = true ∧
    contextArg (.destructMap (.var 0)) = true ∧
    contextArg (.checkArg "f" .int64 (.var 0)) = true ∧
    contextArg (.numericIdentity false (.var 0)) = true ∧
    contextArg (.inc (.var 0)) = true ∧
    contextArg (.inc (.int64 0)) = false ∧
    contextArg (.someQ (.var 0)) = true ∧
    contextArg (.notE (.var 0)) = true ∧
    contextArg (.notE .nil) = false ∧
    contextArg (.andE .nil .nil) = true ∧
    contextArg (.orE .nil .nil) = true ∧
    contextArg (.entry "n" (.var 0) .emptyMap) = true ∧
    contextArg (.vectorCons (.var 0) .emptyVector) = true ∧
    contextArg (.conj .nil (.var 0)) = true ∧
    contextArg (.assoc .nil .nil (.var 0)) = true ∧
    contextArg (.numeric .add (.var 0) .nil) = true ∧
    contextArg (.numeric .add .nil (.var 0)) = true ∧
    contextArg (.numeric .add .nil .nil) = false := by decide

#assay contextArg using contextArg_examples
set_option assay.samples 100 in
set_option assay.maxSize 8 in
#assay generated.contextArg using generated_contextArg_spec

private def maybeStrBool : TEnv := [some (.union .nil .str), some .bool]

theorem refineEnv_examples :
    refineEnv maybeStrBool (.someQ (.var 0)) true = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.someQ (.var 0)) false = [some .nil, some .bool] ∧
    refineEnv maybeStrBool (.at ⟨0, 1⟩ (.someQ (.at ⟨0, 1⟩ (.var 0)))) true =
      [some .str, some .bool] ∧
    refineEnv maybeStrBool (.var 0) true = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.var 0) false = [some .nil, some .bool] ∧
    refineEnv maybeStrBool (.notE (.someQ (.var 0))) true = [some .nil, some .bool] ∧
    refineEnv maybeStrBool (.notE (.someQ (.var 0))) false = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.notE (.notE (.var 0))) true = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.andE (.var 1) (.someQ (.var 0))) true = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.andE (.someQ (.var 0)) (.var 1)) true = [some .str, some .bool] ∧
    refineEnv maybeStrBool (.andE (.var 1) (.someQ (.var 0))) false = maybeStrBool ∧
    refineEnv maybeStrBool (.orE (.var 1) (.notE (.someQ (.var 0)))) false =
      [some .str, some .bool] ∧
    refineEnv maybeStrBool (.orE (.notE (.someQ (.var 0))) (.var 1)) false =
      [some .str, some .bool] ∧
    refineEnv maybeStrBool (.orE (.var 1) (.someQ (.var 0))) true = maybeStrBool ∧
    refineEnv [some (.hmapCons "n" (.union .nil .int64) .hmapNil)]
      (.someQ (.get (.var 0) (.kw "n") .nil)) true = [some (.hmapCons "n" .int64 .hmapNil)] ∧
    refineEnv maybeStrBool (.inc (.var 0)) true = maybeStrBool := by decide

private theorem refinementExamplesPass : decide (type_of% refineEnv_examples) = true :=
  decide_eq_true refineEnv_examples

#assay refineEnv using refineEnv_examples
#assay refineAtom using refinementExamplesPass

theorem collectionTy_examples :
    collectionTy .first (.vector .int64) = some (.union .int64 .nil) ∧
    collectionTy .rest (.vector .int64) = some (.seq .int64) ∧
    collectionTy .next (.seq .bool) = some (.union (.seq .bool) .nil) ∧
    collectionTy .count .hmapNil = some .int64 ∧
    collectionTy .last (.vector .int64) = some (.union .int64 .nil) ∧
    collectionTy .vec (.seq .str) = some (.vector .str) ∧
    collectionTy .seq (.vector .bool) = some (.union (.seq .bool) .nil) ∧
    collectionTy (.containsKey "n") .hmapOpen = some .bool ∧
    collectionTy (.containsKey "n") (.seq .int64) = none ∧
    collectionTy (.test .keyword) .int64 = some .bool ∧
    collectionTy .first .str = none := by decide

theorem conjTy_examples :
    conjTy .bool (.vector .int64) = some (.vector (.union .bool .int64)) ∧
    conjTy .bool (.seq .int64) = some (.seq (.union .bool .int64)) ∧
    conjTy .bool .nil = some (.seq .bool) := by decide

theorem assocTy_examples :
    assocTy "n" .int64 (.hmapCons "n" .nil .hmapNil) = some (.hmapCons "n" .int64 .hmapNil) ∧
    assocTy "m" .int64 (.hmapCons "n" .nil .hmapNil) =
      some (.hmapCons "n" .nil (.hmapCons "m" .int64 .hmapNil)) ∧
    assocTy "n" .str (.hmapOpt "n" .int64 .hmapOpen) = some (.hmapCons "n" .str .hmapOpen) ∧
    assocTy "m" .str (.hmapOpt "n" .int64 .hmapNil) =
      some (.hmapOpt "n" .int64 (.hmapCons "m" .str .hmapNil)) := by decide

theorem numericResult_examples :
    (numericResult .add .int64 .int64 false).verdict = .accepted .int64 ∧
    (numericResult .sub .int64 .int64 false).verdict = .accepted .int64 ∧
    (numericResult .mul .int64 .int64 false).verdict = .accepted .int64 ∧
    (numericResult .lt .int64 .int64 false).verdict = .accepted .bool ∧
    (numericResult .le .int64 .int64 false).verdict = .accepted .bool ∧
    (numericResult .gt .int64 .int64 false).verdict = .accepted .bool ∧
    (numericResult .ge .int64 .int64 false).verdict = .accepted .bool ∧
    (numericResult .eq .int64 .int64 false).verdict = .accepted .bool ∧
    (numericResult .add .int64 .str false).verdict = .definiteTypeError "+" (some .int64) (some .str) ∧
    (numericResult .sub .nil .int64 false).verdict = .definiteTypeError "-" (some .int64) (some .nil) ∧
    (numericResult .mul .str .nil false).verdict =
      .definiteTypeError "*" (some .int64) (some (.union .str .nil)) := by decide

#assay collectionTy using collectionTy_examples
#assay conjTy using conjTy_examples
#assay assocTy using assocTy_examples
#assay numericResult using numericResult_examples

theorem numericIdentityResult_examples :
    numericIdentityResult false .never false = result (.accepted .never) ∧
    numericIdentityResult false .nil false = result (.accepted .nil) ∧
    numericIdentityResult true .int64 false = result (.accepted .int64) ∧
    numericIdentityResult true .str true =
      { result (.definiteTypeError "*" (some (.union .int64 .nil)) (some .str)) with
        diagnostic := true, contextual := true } ∧
    numericIdentityResult false (.union .str .nil) false =
      { result (.possibleTypeError "+" (some (.union .int64 .nil))
          (some (.union .str .nil)) (some (.union .int64 .nil))) with diagnostic := true } := by decide

#assay numericIdentityResult using numericIdentityResult_examples

theorem openMapLookup_examples :
    maySeq (.seq .int64) = true ∧
    maySeq (.union .int64 (.seq .str)) = true ∧
    maySeq (.hmapCons "a" .int64 .hmapOpen) = false ∧
    mayLookupOpenMap (.hmapCons "a" .int64 .hmapOpen) (.kwLit "a") = false ∧
    mayLookupOpenMap (.hmapCons "a" .int64 .hmapOpen) (.kwLit "b") = true ∧
    mayLookupOpenMap (.hmapCons "a" .int64 .hmapOpen) .kw = true ∧
    mayLookupOpenMap (.hmapCons "a" .int64 .hmapNil) (.kwLit "b") = false ∧
    mayLookupOpenMap (.hmapCons "a" .int64 .hmapOpen) .never = false := by decide

#assay maySeq using openMapLookup_examples
#assay mayLookupOpenMap using openMapLookup_examples

theorem subtyCoverage_examples :
    subtyCoverage .never .int64 = .empty ∧
    subtyCoverage .int64 .never = .none ∧
    subtyCoverage .int64 .int64 = .all ∧
    subtyCoverage .str .int64 = .none ∧
    subtyCoverage (.union .int64 .nil) .int64 = .mixed ∧
    subtyCoverage .int64 (.union .int64 .nil) = .all ∧
    subtyCoverage (.kwLit "a") .kw = .all ∧
    subtyCoverage .kw (.kwLit "a") = .mixed ∧
    subtyCoverage (.kwLit "a") (.kwLit "b") = .none ∧
    subtyCoverage (.vector .never) (.vector .int64) = .all ∧
    subtyCoverage (.vector .str) (.vector .int64) = .mixed ∧
    subtyCoverage (.hmapCons "b" .int64 (.hmapCons "a" .str .hmapNil))
      (.hmapCons "a" .str (.hmapCons "b" .int64 .hmapNil)) = .all ∧
    subtyCoverage (.hmapCons "a" .int64 .hmapNil)
      (.hmapCons "b" .int64 .hmapNil) = .none ∧
    subtyCoverage (.hmapCons "a" .int64 (.hmapCons "b" .str .hmapNil))
      (.hmapCons "a" .int64 .hmapOpen) = .all ∧
    subtyCoverage (.hmapCons "a" .int64 (.hmapCons "b" .str .hmapNil))
      (.hmapCons "a" .int64 .hmapNil) = .none ∧
    subtyCoverage (.hmapCons "a" .int64 .hmapOpen)
      (.hmapCons "a" .int64 .hmapNil) = .mixed := by decide

#assay subtyCoverage using subtyCoverage_examples

theorem mapCoverage_examples :
    mapFields (.hmapCons "a" .int64 .hmapOpen) = some ([("a", ⟨true, .int64⟩)], true) ∧
    mapFields (.hmapOpt "a" .int64 .hmapNil) = some ([("a", ⟨false, .int64⟩)], false) ∧
    mapFields (.hmapOpt "a" .int64 (.hmapCons "a" .int64 .hmapNil)) = none ∧
    mapHeaded (.hmapOpt "a" .int64 .hmapNil) = true ∧
    mapFields (.hmapCons "a" .int64 (.hmapCons "b" .str .hmapNil)) =
      some ([("a", ⟨true, .int64⟩), ("b", ⟨true, .str⟩)], false) ∧
    mapFields (.hmapCons "a" .int64 (.hmapCons "a" .str .hmapNil)) = none ∧
    mapFields (.hmapCons "a" .int64 (.union .hmapNil .hmapOpen)) = none ∧
    mapFields .str = none ∧
    mapHeaded .hmapNil = true ∧
    mapHeaded .hmapOpen = true ∧
    mapHeaded (.hmapCons "a" .int64 .hmapNil) = true ∧
    mapHeaded .str = false ∧
    mapHeaded (.union .hmapNil .hmapOpen) = false ∧
    subtyCoverage (.hmapCons "a" .int64 (.hmapCons "a" .str .hmapNil))
      (.hmapCons "a" .int64 .hmapOpen) = .mixed ∧
    subtyCoverage (.hmapCons "a" .int64 (.union .hmapNil .hmapOpen)) .hmapOpen = .mixed ∧
    subtyCoverage (.hmapCons "a" .int64 .hmapNil) .str = .none ∧
    subtyCoverage .str (.hmapCons "a" .int64 .hmapNil) = .none ∧
    subtyCoverage .hmapNil (.hmapCons "a" .int64 .hmapNil) = .none ∧
    subtyCoverage .hmapOpen (.hmapCons "a" .int64 .hmapNil) = .mixed ∧
    subtyCoverage .hmapOpen .hmapOpen = .all ∧
    subtyCoverage (.hmapCons "a" .str .hmapNil) (.hmapCons "a" .int64 .hmapOpen) = .none ∧
    subtyCoverage (.hmapCons "a" (.union .str .int64) .hmapNil)
      (.hmapCons "a" .int64 .hmapOpen) = .mixed ∧
    subtyCoverage (.hmapCons "a" .never .hmapNil) (.hmapCons "a" .int64 .hmapNil) = .all ∧
    subtyCoverage (.hmapCons "a" .int64 .hmapOpen)
      (.hmapCons "a" .int64 (.hmapCons "b" .str .hmapNil)) = .mixed := by decide

theorem optionalCoverage_examples :
    subtyCoverage .hmapNil (.hmapOpt "a" .int64 .hmapNil) = .all ∧
    subtyCoverage .hmapOpen (.hmapOpt "a" .int64 .hmapOpen) = .mixed ∧
    subtyCoverage (.hmapCons "a" .int64 .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .all ∧
    subtyCoverage (.hmapCons "a" .str .hmapNil) (.hmapOpt "a" .int64 .hmapOpen) = .none ∧
    subtyCoverage (.hmapCons "a" .never .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .all ∧
    subtyCoverage (.hmapCons "b" .str .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .none ∧
    subtyCoverage (.hmapCons "b" .str .hmapNil) (.hmapOpt "a" .int64 .hmapOpen) = .all ∧
    subtyCoverage (.hmapOpt "a" .int64 .hmapNil) (.hmapCons "a" .int64 .hmapNil) = .mixed ∧
    subtyCoverage (.hmapOpt "a" .str .hmapNil) (.hmapCons "a" .int64 .hmapNil) = .none ∧
    subtyCoverage (.hmapOpt "a" .never .hmapNil) (.hmapCons "a" .int64 .hmapNil) = .none ∧
    subtyCoverage (.hmapOpt "a" .int64 .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .all ∧
    subtyCoverage (.hmapOpt "a" .str .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .mixed ∧
    subtyCoverage (.hmapOpt "a" .never .hmapNil) (.hmapOpt "a" .int64 .hmapNil) = .all ∧
    subtyCoverage (.hmapOpt "a" .int64 .hmapNil) .hmapNil = .mixed ∧
    subtyCoverage (.hmapOpt "a" .never .hmapNil) .hmapNil = .all ∧
    subtyCoverage (.hmapOpt "a" (.union .int64 .str) .hmapNil)
      (.hmapOpt "a" .int64 .hmapNil) = .mixed := by decide

theorem lookupTy_examples :
    lookupTy "a" .nil (.hmapCons "a" .int64 .hmapNil) = .int64 ∧
    lookupTy "b" .nil (.hmapCons "a" .int64 .hmapNil) = .nil ∧
    lookupTy "a" .nil (.hmapOpt "a" .int64 .hmapNil) = .union .int64 .nil ∧
    lookupTy "b" .nil (.hmapOpt "a" .int64 (.hmapCons "b" .str .hmapNil)) = .str ∧
    lookupTy "a" .nil .never = .never ∧
    lookupTy "a" .nil (.union (.hmapCons "a" .int64 .hmapNil) .nil) = .union .int64 .nil := by
  decide

theorem lookupHitsOpen_examples :
    lookupHitsOpen "a" .hmapOpen = true ∧
    lookupHitsOpen "a" .hmapNil = false ∧
    lookupHitsOpen "a" (.hmapCons "a" .int64 .hmapOpen) = false ∧
    lookupHitsOpen "b" (.hmapCons "a" .int64 .hmapOpen) = true ∧
    lookupHitsOpen "a" (.hmapOpt "a" .int64 .hmapOpen) = false ∧
    lookupHitsOpen "b" (.hmapOpt "a" .int64 .hmapOpen) = true ∧
    lookupHitsOpen "a" (.union .hmapOpen .nil) = true ∧
    lookupHitsOpen "a" (.union .nil .hmapOpen) = true := by decide

theorem refineLookup_examples :
    refineLookup "a" true .never = .never ∧
    refineLookup "a" false .hmapOpen = .hmapOpen ∧
    refineLookup "a" true .hmapNil = .hmapNil ∧
    refineLookup "a" false .hmapNil = .never ∧
    refineLookup "a" false (.union .nil (.hmapCons "a" .int64 .hmapNil)) =
      .hmapCons "a" .int64 .hmapNil ∧
    refineLookup "a" false (.hmapCons "a" (.union .int64 .nil) .hmapNil) =
      .hmapCons "a" .int64 .hmapNil ∧
    refineLookup "a" true (.hmapCons "a" .int64 .hmapNil) = .never ∧
    refineLookup "b" false (.hmapCons "a" .int64 .hmapNil) = .never ∧
    refineLookup "b" true (.hmapCons "a" .int64 .hmapNil) = .hmapCons "a" .int64 .hmapNil ∧
    refineLookup "a" false (.hmapOpt "a" .int64 .hmapOpen) = .hmapCons "a" .int64 .hmapOpen ∧
    refineLookup "a" true (.hmapOpt "a" .int64 .hmapOpen) = .hmapOpt "a" .never .hmapOpen ∧
    refineLookup "a" false (.hmapOpt "a" .nil .hmapOpen) = .never ∧
    refineLookup "b" false (.hmapOpt "a" .int64 .hmapNil) = .never ∧
    refineLookup "b" true (.hmapOpt "a" .int64 .hmapNil) = .hmapOpt "a" .int64 .hmapNil := by
  decide

private theorem mapExamplesPass : decide (type_of% mapCoverage_examples) = true :=
  decide_eq_true mapCoverage_examples

private theorem subtypeExamplesPass : decide (type_of% subtyCoverage_examples) = true :=
  decide_eq_true subtyCoverage_examples

private theorem optionalExamplesPass : decide (type_of% optionalCoverage_examples) = true :=
  decide_eq_true optionalCoverage_examples

#assay consField using mapExamplesPass
#assay mapFields using mapExamplesPass
#assay mapHeaded using mapExamplesPass
#assay fieldCoverage using mapExamplesPass subtypeExamplesPass optionalExamplesPass
#assay mapCoverage using mapExamplesPass subtypeExamplesPass optionalExamplesPass
#assay lookupTy using lookupTy_examples
#assay lookupHitsOpen using lookupHitsOpen_examples
#assay refineLookup using refineLookup_examples
