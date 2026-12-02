(when-not (= "1.12.7" (clojure-version))
  (throw (ex-info "Unexpected Clojure version" {:actual (clojure-version)})))

(doseq [[label expected actual]
        [["absent key uses the default" 0 (get {} :n 0)]
         ["present nil ignores the default" nil (get {:n nil} :n 0)]
         ["keyword lookup" 7 (:n {:n 7})]
         ["local lookup and Long inc" 8 (let [m {:n 7}] (inc (get m :n)))]]]
  (when-not (= expected actual)
    (throw (ex-info label {:expected expected :actual actual}))))

(println "Clojure 1.12.7 oracle smoke tests passed")
