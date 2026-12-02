import Cljsound.Types

namespace Cljsound

inductive Verdict where
  | accepted (ty : Ty)
  | definiteTypeError (code : String) (expected actual : Option Ty)
  | possibleTypeError (code : String) (expected actual ty : Option Ty)
  | unchecked (reason : String)
  deriving Repr, DecidableEq

structure Finding where
  span : Span
  verdict : Verdict
  diagnostic : Bool := false
  contextual : Bool := false
  deriving Repr, DecidableEq

structure Inference where
  verdict : Verdict
  findings : List Finding := []
  diagnostic : Bool := false
  contextual : Bool := false
  deriving Repr

abbrev TEnv := List (Option Ty)

def constrain (env : TEnv) (i : Nat) (f : Ty → Ty) : TEnv :=
  env.modify i (Option.map f)

def refineEnv (env : TEnv) (test : CoreExpr) (branch : Bool) : TEnv :=
  match test.bare with
  | .someQ arg =>
    match arg.bare with
    | .var i => constrain env i (keepNil (!branch))
    | .get map key fallback =>
      match map.bare, key.bare, fallback.bare with
      | .var i, .kw k, .nil => constrain env i (refineLookup k (!branch))
      | _, _, _ => env
    | _ => env
  | .var i =>
    if branch then constrain env i (keepNil false) else constrain env i keepFalsy
  | _ => env

def result (v : Verdict) : Inference := ⟨v, [], false, false⟩

def blocked : Verdict → Verdict
  | .unchecked reason => .unchecked reason
  | _ => .unchecked "subexpression-error"

def withType (a : Inference) (f : Ty → Inference) : Inference :=
  match a.verdict with
  | .accepted ty =>
    let b := f ty
    { b with findings := a.findings ++ b.findings }
  | verdict => { result (blocked verdict) with findings := a.findings }

def child (span : Span) (a : Inference) : Inference :=
  { a with findings := ⟨span, a.verdict, a.diagnostic, a.contextual⟩ :: a.findings
           diagnostic := false }

def contextArg : CoreExpr → Bool
  | .at _ e | .seq _ e => contextArg e
  | .var _ | .get .. | .ifE .. | .letE .. => true
  | _ => false

def infer (env : TEnv) : CoreExpr → Inference
  | .at span expr => child span (infer env expr)
  | .unchecked why => result (.unchecked why)
  | .wrongArity op count =>
    { result (.definiteTypeError (op ++ "-arity:" ++ toString count) none none) with
        diagnostic := true }
  | .nil => result (.accepted .nil)
  | .bool _ => result (.accepted .bool)
  | .int64 _ => result (.accepted .int64)
  | .str _ => result (.accepted .str)
  | .kw k => result (.accepted (.kwLit k))
  | .var i =>
    match env[i]?.join with
    | some ty => result (.accepted ty)
    | none => result (.unchecked "external-input")
  | .emptyMap => result (.accepted .hmapNil)
  | .entry key value rest => withType (infer env value) fun a =>
    withType (infer env rest) fun b =>
      if mapShape b then result (.accepted (.hmapCons key a b))
      else result (.unchecked "invalid-map-ast")
  | .letE binder value body =>
    let a := infer env value
    let ty := match a.verdict with | .accepted t => some t | _ => none
    let b := infer (ty :: env) body
    { (match ty with | some _ => b | none => result (blocked a.verdict)) with
      findings := a.findings ++ ⟨binder, a.verdict, false, false⟩ :: b.findings }
  | .seq first rest =>
    let a := infer env first
    let b := infer env rest
    { (match a.verdict with | .accepted _ => b | v => result (blocked v)) with
      findings := a.findings ++ b.findings }
  | .ifE test yes no =>
    let a := infer env test
    let b := infer (refineEnv env test true) yes
    let c := infer (refineEnv env test false) no
    let verdict := match a.verdict, b.verdict, c.verdict with
      | .accepted _, .accepted l, .accepted r => .accepted (join l r)
      | v, w, x => match v, w with
        | .accepted _, .accepted _ => blocked x
        | .accepted _, _ => blocked w
        | _, _ => blocked v
    { result verdict with findings := a.findings ++ b.findings ++ c.findings }
  | .someQ arg => withType (infer env arg) fun _ => result (.accepted .bool)
  | .inc arg => withType (infer env arg) fun actual =>
    let (verdict, diagnostic) := match intCoverage actual with
      | .empty => (.accepted .never, false)
      | .all => (.accepted .int64, false)
      | .none => (.definiteTypeError "inc" (some .int64) (some actual), true)
      | .mixed => (.possibleTypeError "inc" (some .int64) (some actual) (some .int64), true)
    { result verdict with diagnostic, contextual := contextArg arg }
  | .get map key fallback =>
    let a := infer env map
    let b := infer env key
    let c := infer env fallback
    let checked := withType a fun m => withType b fun k => withType c fun d =>
        if mayIndexString m k then result (.unchecked "indexed-string-get")
        else result (.accepted (getTy m d k))
    { checked with findings := a.findings ++ b.findings ++ c.findings }

private def fitsTypeBudget (ty : Ty) : Bool :=
  (ty.consume 512).isSome

-- The Rust representation expands shared Lean types into trees.
def limitVerdict : Verdict → Verdict
  | .accepted ty =>
    if fitsTypeBudget ty then .accepted ty else .unchecked "type-size-limit"
  | .definiteTypeError code expected actual =>
    .definiteTypeError code (expected.filter fitsTypeBudget) (actual.filter fitsTypeBudget)
  | .possibleTypeError code expected actual ty =>
    .possibleTypeError code (expected.filter fitsTypeBudget) (actual.filter fitsTypeBudget)
      (ty.filter fitsTypeBudget)
  | .unchecked why => .unchecked why

def checkExpr (env : TEnv) (expr : CoreExpr) : Verdict :=
  limitVerdict (infer env expr).verdict

end Cljsound
