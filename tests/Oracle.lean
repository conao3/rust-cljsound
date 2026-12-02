import Cljsound.Semantics

open Cljsound

private def n := CoreExpr.kw "n"
private def lookup (m : CoreExpr) := CoreExpr.get m n .nil
private def withN (v : CoreExpr) := CoreExpr.entry "n" v .emptyMap

private def casesToCompare : List (String × CoreExpr) :=
  [ ("inc", .inc (.int64 7))
  , ("overflow", .inc (.int64 9223372036854775807))
  , ("inc-string", .inc (.str "7"))
  , ("inc-nil", .inc .nil)
  , ("inc-bool", .inc (.bool true))
  , ("inc-keyword", .inc n)
  , ("inc-map", .inc .emptyMap)
  , ("inc-arity", .wrongArity "inc" 2)
  , ("get-arity", .wrongArity "get" 1)
  , ("keyword-arity", .wrongArity "keyword lookup" 0)
  , ("some-arity", .wrongArity "some?" 2)
  , ("default", .get .emptyMap n (.int64 0))
  , ("present-nil", .get (withN .nil) n (.int64 0))
  , ("no-default", lookup .emptyMap)
  , ("keyword-lookup", lookup (withN (.int64 7)))
  , ("keyword-default", .get .emptyMap n (.str "absent"))
  , ("different-key-type", .get (withN (.int64 7)) (.str "n") (.int64 1))
  , ("non-map", .get (.int64 7) n (.int64 1))
  , ("let", .letE ⟨0, 0⟩ (withN (.int64 7)) (.inc (lookup (.var 0))))
  , ("false-branch", .ifE (.bool false) (.str "then") (.str "else"))
  , ("true-branch", .ifE (.int64 0) (.str "then") (.str "else"))
  , ("some-nil", .someQ .nil)
  , ("some-false", .someQ (.bool false))
  , ("eager-default", .get (withN (.int64 7)) n (.inc (.str "7")))
  ]

private def observe : Outcome → String
  | .ok .nil => "nil"
  | .ok (.bool b) => s!"bool:{b}"
  | .ok (.int64 n) => s!"long:{n}"
  | .ok (.str s) => s!"string:{s}"
  | .ok _ => "unexpected-value"
  | .error (.runtimeError "long-overflow") => "overflow"
  | .error (.typeError op) => s!"type-error:{op}"
  | .error _ => "unexpected-failure"

def main : IO Unit :=
  for (label, expr) in casesToCompare do
    IO.println s!"{label}\t{observe (eval expr.cost [] expr)}"
