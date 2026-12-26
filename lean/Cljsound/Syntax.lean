namespace Cljsound

inductive Predicate where
  | boolean | integer | string | keyword | vector | map | seq | coll | sequential
  | trueQ | falseQ | truthy
  deriving Repr, DecidableEq

inductive CollectionOp where
  | first | rest | next | count | last | vec | seq
  | test (pred : Predicate)
  | containsKey (key : String)
  deriving Repr, DecidableEq

inductive NumericOp where
  | add | sub | mul | lt | le | gt | ge | eq
  deriving Repr, DecidableEq

def NumericOp.name : NumericOp → String
  | .add => "+"
  | .sub => "-"
  | .mul => "*"
  | .lt => "<"
  | .le => "<="
  | .gt => ">"
  | .ge => ">="
  | .eq => "=="

structure Span where
  start : UInt64
  stop : UInt64
  deriving Repr, DecidableEq

inductive Ty where
  | never
  | nil
  | bool
  | int64
  | str
  | kw
  | kwLit (name : String)
  | hmapNil
  | hmapOpen
  | hmapCons (key : String) (value rest : Ty)
  | hmapOpt (key : String) (value rest : Ty)
  | vector (elem : Ty)
  | seq (elem : Ty)
  | union (left right : Ty)
  deriving Repr, BEq, DecidableEq

inductive CoreExpr where
  | at (span : Span) (expr : CoreExpr)
  | unchecked (reason : String)
  | wrongArity (operation : String) (actual : Nat)
  | nil
  | bool (value : Bool)
  | int64 (value : Int64)
  | str (value : String)
  | kw (name : String)
  | var (index : Nat)
  | emptyMap
  | entry (key : String) (value rest : CoreExpr)
  | emptyVector
  | vectorCons (value rest : CoreExpr)
  | collection (op : CollectionOp) (arg : CoreExpr)
  | numeric (op : NumericOp) (left right : CoreExpr)
  | numericIdentity (multiply : Bool) (arg : CoreExpr)
  | conj (coll item : CoreExpr)
  | assoc (map key value : CoreExpr)
  | letE (binder : Span) (value body : CoreExpr)
  | assumeInputs (inputs : List (Option Ty)) (body : CoreExpr)
  | checkArg (callee : String) (expected : Ty) (arg : CoreExpr)
  | contractCall (args : CoreExpr)
  | assumeCall (clantic : Bool) (callSpan : Span) (args : CoreExpr) (ret : Ty) (body : CoreExpr)
  | destructMap (arg : CoreExpr)
  | seq (first rest : CoreExpr)
  | ifE (test yes no : CoreExpr)
  | someQ (arg : CoreExpr)
  | notE (arg : CoreExpr)
  | andE (left right : CoreExpr)
  | orE (left right : CoreExpr)
  | inc (arg : CoreExpr)
  | get (map key fallback : CoreExpr)
  deriving Repr, DecidableEq

def CoreExpr.bare : CoreExpr → CoreExpr
  | .at _ e => e.bare
  | e => e

end Cljsound
