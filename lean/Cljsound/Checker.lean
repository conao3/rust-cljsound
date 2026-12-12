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
  contract : Bool := false
  clantic : Bool := false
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

def refineAtom (env : TEnv) (test : CoreExpr) (branch : Bool) : TEnv :=
  match test with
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

-- Occurrence typing: `refineEnv env test b` narrows the local bindings in `env`
-- to what holds whenever `test` evaluates to a value whose truthiness is `b`.
-- `and` refines only its true outcome and `or` only its false outcome; each
-- chains the refinements of its operands from left to right.
def refineEnv (env : TEnv) (test : CoreExpr) (branch : Bool) : TEnv :=
  match test with
  | .at _ e => refineEnv env e branch
  | .notE arg => refineEnv env arg (!branch)
  | .andE left right =>
    if branch then refineEnv (refineEnv env left true) right true else env
  | .orE left right =>
    if branch then env else refineEnv (refineEnv env left false) right false
  | test => refineAtom env test branch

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
  { a with findings := ⟨span, a.verdict, a.diagnostic, a.contextual, false, false⟩ :: a.findings
           diagnostic := false }

def contextArg : CoreExpr → Bool
  | .at span e => span.start < span.stop && contextArg e
  | .seq _ e | .collection _ e | .numericIdentity _ e | .destructMap e | .checkArg _ _ e
  | .inc e | .someQ e | .notE e =>
    contextArg e
  | .entry _ a b | .vectorCons a b | .conj a b | .numeric _ a b => contextArg a || contextArg b
  | .assoc m k v => contextArg m || contextArg k || contextArg v
  | .var _ | .get .. | .ifE .. | .letE .. | .andE .. | .orE .. => true
  | _ => false

def numericResult (op : NumericOp) (a b : Ty) (contextual : Bool) : Inference :=
  let actual := if intCoverage a = .all then b
    else if intCoverage b = .all then a else join a b
  match (intCoverage a).product (intCoverage b) with
  | .empty => result (.accepted .never)
  | .all => result (.accepted op.resultTy)
  | .none =>
    { result (.definiteTypeError op.name (some .int64) (some actual)) with
      diagnostic := true, contextual }
  | .mixed =>
    { result (.possibleTypeError op.name (some .int64) (some actual) (some op.resultTy)) with
      diagnostic := true, contextual }

def numericIdentityResult (multiply : Bool) (actual : Ty) (contextual : Bool) : Inference :=
  let name := if multiply then "*" else "+"
  let expected := join .int64 .nil
  match numericIdentityCoverage actual with
  | .empty => result (.accepted .never)
  | .all => result (.accepted actual)
  | .none =>
    { result (.definiteTypeError name (some expected) (some actual)) with
      diagnostic := true, contextual }
  | .mixed =>
    { result (.possibleTypeError name (some expected) (some actual) (some expected)) with
      diagnostic := true, contextual }

def Finding.markContract (f : Finding) : Finding := { f with contract := true }

def Finding.markCallArgument (clantic : Bool) (f : Finding) : Finding :=
  if clantic then f else f.markContract

def Finding.markCallAssumption (clantic : Bool) (f : Finding) : Finding :=
  if clantic then { f with clantic := true } else f.markContract

theorem Finding.markContract_spec (f : Finding) :
    f.markContract = { f with contract := true } := rfl

def infer (env : TEnv) : CoreExpr → Inference
  | .at span expr => child span (infer env expr)
  | .unchecked why => result (.unchecked why)
  | .assumeInputs inputs body =>
    { result (.unchecked "definition") with
      findings := (infer inputs body).findings.map
        Finding.markContract }
  | .checkArg callee expected arg => withType (infer env arg) fun actual =>
    match subtyCoverage actual expected with
    | .empty | .all => result (.accepted actual)
    | .none =>
      { result (.definiteTypeError callee (some expected) (some actual)) with
        diagnostic := true, contextual := true }
    | .mixed =>
      { result (.possibleTypeError callee (some expected) (some actual) (some expected)) with
        diagnostic := true, contextual := true }
  | .contractCall args =>
    { result (.unchecked "contract-call") with
      findings := (infer env args).findings.map Finding.markContract }
  | .assumeCall clantic callSpan args ret body =>
    let a := infer env args
    let b := infer (some ret :: env) body
    { result (.unchecked "contract-call") with
      findings := a.findings.map (Finding.markCallArgument clantic) ++
        ⟨callSpan, .accepted ret, false, false, !clantic, clantic⟩ ::
        b.findings.map (Finding.markCallAssumption clantic) }
  | .destructMap arg => withType (infer env arg) fun ty =>
    if maySeq ty then result (.unchecked "seq-map-destructuring")
    else result (.accepted ty)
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
  | .emptyVector => result (.accepted (.vector .never))
  | .vectorCons value rest =>
    let a := infer env value
    let b := infer env rest
    let checked := withType a fun elem => withType b fun tail =>
      match tail with
      | .vector items => result (.accepted (.vector (join elem items)))
      | _ => result (.unchecked "invalid-vector-ast")
    { checked with findings := a.findings ++ b.findings }
  | .collection op arg => withType (infer env arg) fun ty =>
    match collectionTy op ty with
    | some out => result (.accepted out)
    | none => result (.unchecked "collection-input")
  | .numeric op left right =>
    let a := infer env left
    let b := infer env right
    let checked := withType a fun l => withType b fun r =>
      numericResult op l r (contextArg left || contextArg right)
    { checked with findings := a.findings ++ b.findings }
  | .numericIdentity multiply arg => withType (infer env arg) fun ty =>
    numericIdentityResult multiply ty (contextArg arg)
  | .conj coll item =>
    let a := infer env coll
    let b := infer env item
    let checked := withType a fun l => withType b fun r =>
      match conjTy r l with
      | some out => result (.accepted out)
      | none => result (.unchecked "conj-input")
    { checked with findings := a.findings ++ b.findings }
  | .assoc map key value =>
    let a := infer env map
    let b := infer env key
    let c := infer env value
    let checked := withType a fun m => withType b fun k => withType c fun v =>
      match k with
      | .kwLit name =>
        match assocTy name v m with
        | some out => result (.accepted out)
        | none => result (.unchecked "assoc-input")
      | _ => result (.unchecked "assoc-key")
    { checked with findings := a.findings ++ b.findings ++ c.findings }
  | .letE binder value body =>
    let a := infer env value
    let ty := match a.verdict with | .accepted t => some t | _ => none
    let b := infer (ty :: env) body
    { (match ty with | some _ => b | none => result (blocked a.verdict)) with
      findings := a.findings ++ ⟨binder, a.verdict, false, false, false, false⟩ :: b.findings }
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
  | .notE arg => withType (infer env arg) fun _ => result (.accepted .bool)
  | .andE left right =>
    let a := infer env left
    let b := infer (refineEnv env left true) right
    let verdict := match a.verdict, b.verdict with
      | .accepted l, .accepted r => .accepted (join r (keepFalsy l))
      | .accepted _, w => blocked w
      | v, _ => blocked v
    { result verdict with findings := a.findings ++ b.findings }
  | .orE left right =>
    let a := infer env left
    let b := infer (refineEnv env left false) right
    let verdict := match a.verdict, b.verdict with
      | .accepted l, .accepted r => .accepted (join (keepNil false l) r)
      | .accepted _, w => blocked w
      | v, _ => blocked v
    { result verdict with findings := a.findings ++ b.findings }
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
        else if mayIndexVector m k then result (.unchecked "indexed-vector-get")
        else if mayLookupOpenMap m k then result (.unchecked "open-map-key")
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

theorem assumeInputs_findings (env : TEnv) (inputs : TEnv) (body : CoreExpr) :
    (infer env (.assumeInputs inputs body)).findings =
      (infer inputs body).findings.map
        (fun finding => { finding with contract := true }) := rfl

end Cljsound
