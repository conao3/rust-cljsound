namespace Cljsound

structure Span where
  start : UInt64
  stop : UInt64
  deriving Repr, DecidableEq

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
  | letE (binder : Span) (value body : CoreExpr)
  | seq (first rest : CoreExpr)
  | ifE (test yes no : CoreExpr)
  | someQ (arg : CoreExpr)
  | inc (arg : CoreExpr)
  | get (map key fallback : CoreExpr)
  deriving Repr, DecidableEq

def CoreExpr.bare : CoreExpr → CoreExpr
  | .at _ e => e.bare
  | e => e

end Cljsound
