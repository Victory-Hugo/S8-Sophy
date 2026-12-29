import dr.inference.trace.*;
import java.util.*;
import java.nio.file.*;
public class TracerProbe {
 public static void main(String[] args) throws Exception {
 System.out.println(Paths.get(TraceDistribution.class.getProtectionDomain().getCodeSource().getLocation().toURI()).getFileName());
 for (String f:args) {
 List<Double> x=new ArrayList<>();
 Files.lines(Paths.get(f)).skip(1).forEach(line -> x.add(Double.valueOf(line.split("\\t")[1])));
 TraceDistribution t=new TraceDistribution(x,TraceType.REAL);
 System.out.println(Paths.get(f).getFileName()+" "+t.getSize()+" "+t.getMedian()+" "+t.getLowerHPD()+" "+t.getUpperHPD());
 }
 }
}
