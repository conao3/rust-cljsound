leanfran::lean! {
    #[lean(imports = ["Cljsound.Api"])]
    pub mod generated;
    r#"
    def checkModule (exprs : List Cljsound.CoreExpr) :
        List (Cljsound.Verdict × List Cljsound.Finding) :=
      Cljsound.checkModule exprs

    def hoverAt (findings : List Cljsound.Finding) (cursor : UInt64) :
        Option Cljsound.Finding :=
      Cljsound.hoverAt findings cursor

    def contextArg (expr : Cljsound.CoreExpr) : Bool :=
      Cljsound.contextArg expr
    "#
}
