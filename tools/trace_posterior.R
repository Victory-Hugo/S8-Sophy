# Independent validation. Never called by production code.
suppressPackageStartupMessages(library(posterior))
if (as.character(packageVersion("posterior")) != "1.8.1") stop("Need posterior 1.8.1")
args <- commandArgs(TRUE)
options(digits=17)
files <- lapply(args, read.delim, check.names=FALSE)
cat("posterior\t", as.character(packageVersion("posterior")), "\n", sep="")
for (param in names(files[[1]])[-1]) {
  x <- do.call(cbind, lapply(files, function(df)df[[param]]))
  bulk <- posterior:::.rhat(posterior::z_scale(posterior:::.split_chains(x)))
  folded <- posterior:::.rhat(posterior::z_scale(posterior:::.split_chains(posterior:::fold_draws(x))))
  metrics <- c(rhat(x), bulk, folded, ess_bulk(x), ess_tail(x), ess_mean(x), mcse_mean(x))
  cat(paste(c(param,sprintf("%.17g",metrics)),collapse="\t"),"\n",sep="")
}
