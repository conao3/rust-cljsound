import Cljsound.Syntax

namespace Cljsound

inductive Val where
  | nil
  | bool (value : Bool)
  | int64 (value : Int64)
  | str (value : String)
  | kw (name : String)
  | hmap (entries : List (String × Val))
  deriving Repr

inductive Failure where
  | typeError (code : String)
  | runtimeError (code : String)
  | outOfFuel
  | unknown (reason : String)
  deriving Repr, DecidableEq

abbrev Outcome := Except Failure Val
abbrev VEnv := List Val

def Val.isNil : Val → Bool
  | .nil => true
  | _ => false

def Val.truthy : Val → Bool
  | .nil => false
  | .bool b => b
  | _ => true

def getValue (map key fallback : Val) : Val :=
  match map, key with
  | .hmap entries, .kw k => (entries.lookup k).getD fallback
  | _, _ => fallback

def getOutcome (map key fallback : Val) : Outcome :=
  match map, key with
  | .str _, .int64 _ => .error (.unknown "indexed-string-get")
  | _, _ => .ok (getValue map key fallback)

def incValue : Val → Outcome
  | .int64 n =>
    if n == 9223372036854775807 then .error (.runtimeError "long-overflow")
    else .ok (.int64 (n + 1))
  | _ => .error (.typeError "inc")

def insertEntry (key : String) (value rest : Val) : Outcome :=
  match rest with
  | .hmap entries =>
    if (entries.lookup key).isSome then .error (.runtimeError "duplicate-key")
    else .ok (.hmap ((key, value) :: entries))
  | _ => .error (.unknown "invalid-map-ast")

def run (env : VEnv) : CoreExpr → Outcome
  | .at _ e => run env e
  | .unchecked reason => .error (.unknown reason)
  | .wrongArity op _ => .error (.typeError op)
  | .nil => .ok .nil
  | .bool b => .ok (.bool b)
  | .int64 v => .ok (.int64 v)
  | .str v => .ok (.str v)
  | .kw name => .ok (.kw name)
  | .var i =>
    match env[i]? with
    | some v => .ok v
    | none => .error (.unknown "unbound-variable")
  | .emptyMap => .ok (.hmap [])
  | .entry key value rest => (run env value).bind fun v =>
    (run env rest).bind (insertEntry key v)
  | .letE _ value body => (run env value).bind fun v => run (v :: env) body
  | .seq first rest => (run env first).bind fun _ => run env rest
  | .ifE test yes no => (run env test).bind fun v =>
    if v.truthy then run env yes else run env no
  | .someQ arg => (run env arg).bind fun v => .ok (.bool (!v.isNil))
  | .inc arg => (run env arg).bind incValue
  | .get map key fallback => (run env map).bind fun m =>
    (run env key).bind fun k => (run env fallback).bind (getOutcome m k)

def CoreExpr.cost : CoreExpr → Nat
  | .at _ e | .someQ e | .inc e => e.cost + 1
  | .entry _ l r | .seq l r | .letE _ l r => max l.cost r.cost + 1
  | .get a b c | .ifE a b c => max a.cost (max b.cost c.cost) + 1
  | _ => 1

def eval (fuel : Nat) (env : VEnv) (expr : CoreExpr) : Outcome :=
  if expr.cost ≤ fuel then run env expr else .error .outOfFuel

end Cljsound
