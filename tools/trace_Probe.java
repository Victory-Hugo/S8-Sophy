// Validation-only driver for the unmodified BEAST X, Tracer and BEAST.app JARs.
import java.io.*;
import java.nio.file.*;
import java.util.*;
import dr.inference.trace.*;
import beastfx.app.tools.LogAnalyser;

class TraceProbe {
    static void row(String name,int count,double...values) {
        StringJoiner s=new StringJoiner("\t");
        s.add("RESULT").add(name).add(Integer.toString(count));
        for(double v:values)s.add(Double.toString(v));
        System.out.println(s);
    }
    static void aicm(List<Double> x,String name,Path path)throws Exception{
        MarginalLikelihoodAnalysis h=new MarginalLikelihoodAnalysis(x,name,0,"aicm",0);
        List<Double> stats=new ArrayList<>();
        for(String line:Files.readAllLines(path)){
            List<Double> sample=new ArrayList<>();
            for(String token:line.split("\t"))sample.add(x.get(Integer.parseInt(token)));
            if(sample.size()!=x.size())throw new IOException("resample width");
            stats.add(h.logMarginalLikelihoodAICM(sample));
        }
        double mean=stats.stream().mapToDouble(Double::doubleValue).average().orElseThrow();
        double var=stats.stream().mapToDouble(v->(v-mean)*(v-mean)).sum()/(stats.size()-1);
        row("AICM",stats.size(),h.logMarginalLikelihoodAICM(x),Math.sqrt(var));
    }
    static void x(String input,long burn,String[]args)throws Exception{
        File file=new File(input);
        LogFileTraces t=new LogFileTraces(file.getName(),file);
        t.loadTraces();
        if(burn>=0)t.setBurnIn(burn);
        System.out.println("CLASS\t"+Paths.get(TraceCorrelation.class.getProtectionDomain().getCodeSource().getLocation().toURI()).getFileName());
        System.out.println("INPUT\t"+t.getBurnIn()+"\t"+t.getBurninStateCount()+"\t"+t.getStepSize()+"\t"+t.getMaxState());
        for(int i=0;i<t.getTraceCount();i++){
            t.analyseTrace(i);
            TraceCorrelation s=t.getCorrelationStatistics(i);
            row(t.getTraceName(i),s.getSize(),s.getMean(),s.getStdErrorOfMean(),s.getStdError(),s.getMedian(),
                  s.getLowerHPD(),s.getUpperHPD(),s.getACT(),s.getESS(),s.hasGeometricMean()?s.getGeometricMean():Double.NaN,
                  s.getVariance(),s.getHpdLowerCustom(),s.getHpdUpperCustom(),s.getMinimum(),s.getMaximum(),s.getQ1(),
                  s.getQ3(),s.getLowerCPD(),s.getUpperCPD());
            if(i==0&&args.length>3)aicm(t.getValues(i),t.getTraceName(i),Path.of(args[3]));
        }
    }
    static void fx(String input,int percentage)throws Exception{
        LogAnalyser f=new LogAnalyser(input,percentage,true);
        System.out.println("CLASS\t"+Paths.get(LogAnalyser.class.getProtectionDomain().getCodeSource().getLocation().toURI()).getFileName());
        for(String name:f.getLabels()){
           row(name,f.getTrace(name).length,f.getMean(name),f.getStdError(name),f.getStdDev(name),f.getMedian(name),f.get95HPDlow(name),f.get95HPDup(name),f.getACT(name),f.getESS(name),f.getGeometricMean(name));
        }
    }
    public static void main(String[] args)throws Exception{
        Locale.setDefault(Locale.US);
        if("beast2".equals(args[0]))fx(args[1],Integer.parseInt(args[2]));
        else x(args[1],Long.parseLong(args[2]),args);
    }
}
