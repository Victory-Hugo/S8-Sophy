// Validation helper for the unchanged Tracer 1.7.2 desktop release.
// Compile together with trace_Tracer.java, run under an offscreen X display.
package tracer.application;

import dr.inference.trace.LogFileTraces;
import dr.stats.Variate;
import tracer.analysis.*;
import java.awt.*;
import java.awt.event.ActionEvent;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.List;
import javax.swing.*;

class HistoryDriver extends TraceDriver {
    static File trees;
    static boolean skygridOnly;
    static final String[] roles={"n0","proportion","rate","doubling","shape","spike","spikeTime","transition","logisticRate","n2","rate2","ancestral","duration","ancestralRate","rate3","transition2"};
    static final String[] models={"constant","exponential","exponential-doubling","logistic","logistic-doubling","expansion","expansion-doubling","constant-exponential","constant-logistic","constant-exponential-constant-size","constant-exponential-constant-rate","exponential-exponential","exponential-logistic","boom-bust","two-epoch","three-epoch"};
    static void combo(JComboBox<?> box,String name)throws Exception{
        box.setSelectedItem(name);
        if(!name.equals(box.getSelectedItem()))throw new IOException("unavailable entry "+name);
    }
    static List<?> layers(TemporalAnalysisFrame view)throws Exception{
        return ((TemporalAnalysisPlotPanel)field(view,"temporalAnalysisPlotPanel")).getAnalysisData();
    }
    static void export(String key,TemporalAnalysisFrame view)throws Exception{
        edt(()->{
           List<?> layers=layers(view);
           Object layer=layers.get(layers.size()-1);
           if(skygridOnly){
               Object plot=field(view,"temporalAnalysisPlotPanel");
               ((JCheckBox)field(plot,"solidIntervalCheckBox")).setSelected(true);
               combo((JComboBox<?>)field(plot,"meanMedianComboBox"),"Median");
               view.validate();
               dr.app.gui.chart.JChart chart=(dr.app.gui.chart.JChart)field(plot,"demoChart");
               java.awt.image.BufferedImage image=new java.awt.image.BufferedImage(
                       view.getWidth(),view.getHeight(),java.awt.image.BufferedImage.TYPE_INT_RGB);
               Graphics2D graphics=image.createGraphics();
               try{view.printAll(graphics);}finally{graphics.dispose();}
               javax.imageio.ImageIO.write(image,"png",output.resolve("skygrid.png").toFile());
               log("axis","x","range",true,chart.getXAxis().getMinAxis(),chart.getXAxis().getMaxAxis());
               log("axis","y",chart.getYAxis().getClass().getSimpleName(),true,chart.getYAxis().getMinAxis(),chart.getYAxis().getMaxAxis());
               for(String metric:new String[]{"timeLower","timeMedian","timeMean","timeUpper"})
                   log("root","mark",metric,true,field(layer,metric),"");
           }
           Variate.D[] data=new Variate.D[5];int index=0;
           for(String f:new String[]{"xData","yDataMean","yDataMedian","yDataLower","yDataUpper"})data[index++]=(Variate.D)field(layer,f);
           log(key,"layer",field(layer,"title"),true,data[0].getCount(),view.getMinTime()+".."+view.getMaxTime());
           try(BufferedWriter w=Files.newBufferedWriter(output.resolve(key+".tsv"),StandardCharsets.UTF_8,StandardOpenOption.CREATE_NEW)){
               w.write("time\tmean\tmedian\tlower\tupper\n");
               for(int i=0;i<data[0].getCount();i++){
                   for(int j=0;j<data.length;j++){
                       if(j!=0)w.write("\t");
                       w.write(data[j]==null?"NaN":String.valueOf(data[j].get(i)));
                   }
                   w.newLine();
               }
           }
           return null;
        });
        inspectMenu(key+".window",view);
        inspect(key+".window",view);
    }
    static void configure(Dialog d, Object panel,String key,int id,int change,boolean growth)throws Exception{
        if(key.equals("time-density")){
            combo((JComboBox<?>)field(panel,"traceCombo"),"transition");
        } else {
            if(id>=0){
                ((JComboBox<?>)field(panel,"demographicCombo")).setSelectedIndex(id);
                JComboBox<?>[] boxes=(JComboBox<?>[])field(panel,"argumentCombos");
                for(int k=0;k<roles.length;k++){
                    String selected=id==8 && k==1?"ancestral":roles[k];
                    if(id==0)log("automatic","role",roles[k],true,boxes[k].getSelectedItem(),selected);
                    combo(boxes[k],selected);
                }
            } else if(!key.equals("lineages")){
                JComboBox<?>[] boxes=(JComboBox<?>[])field(panel,"argumentCombos");
                if(key.equals("skygrid")){
                    combo(boxes[0],"skygrid.logPopSize");combo(boxes[1],"skygrid.cutOff");
                }else if(key.equals("skyride"))combo(boxes[0],"skyride.logPopSize");
                else{
                    combo(boxes[0],change==0?"bPopSizes":"linearPop");
                    combo(boxes[1],"bGroupSizes");
                    ((JComboBox<?>)field(panel,"changeTypeCombo")).setSelectedIndex(change);
                    ((JCheckBox)field(panel,"ratePlotCheck")).setSelected(growth);
                }
            }
            combo((JComboBox<?>)field(panel,"rootHeightCombo"),"rootHeight");
            if(key.startsWith("root-")){
                ((JComboBox<?>)field(panel,"maxHeightCombo")).setSelectedIndex(change);
                ((JTextField)field(panel,"binCountField")).setText("21");
                ((JTextField)field(panel,"maxHeightField")).setText("7.75");
                boolean calendar=key.contains("calendar"), manual=key.contains("manual");
                ((JTextField)field(panel,"ageOfYoungestField")).setText(calendar?"2025.5":key.endsWith("offset")?"-1.5":"0.0");
                ((JCheckBox)field(panel,"manualRangeCheckBox")).setSelected(manual);
                if(manual){
                    ((JTextField)field(panel,"minTimeField")).setText(calendar?"2016.5":"2.0");
                    ((JTextField)field(panel,"maxTimeField")).setText(calendar?"2024.0":"10.0");
                }
            }
            if(id<0&&!key.equals("skygrid")){
                JButton choose=(JButton)field(panel,"button");
                SwingUtilities.invokeLater(()->choose.doClick(0));
            }
        }
        inspect(key+".settings",d);
    }
    static void analyse(String key,Action action,String member,boolean added,int id,int change,boolean growth)throws Exception{
        TemporalAnalysisFrame temporal=(TemporalAnalysisFrame)field(frame,"temporalAnalysisFrame");
        int n=added ? layers(temporal).size() : 0;
        Set<Frame> previous=new HashSet<>(Arrays.asList(Frame.getFrames()));
        if(!action.isEnabled())throw new IOException("action disabled for "+key);
        SwingUtilities.invokeLater(()->action.actionPerformed(new ActionEvent(frame,0,key)));
        final Dialog[] active={null};
        boolean needFile=id<0&& !key.equals("time-density")&&!key.equals("skygrid");
        boolean[] fileDone={!needFile};
        waitUntil("configuration "+key,()->{
            if(!fileDone[0]){
                for(Window w:Window.getWindows())if(w instanceof FileDialog && w.isShowing()){
                    FileDialog dialog=(FileDialog)w;
                    dialog.setDirectory(trees.getParent());dialog.setFile(trees.getName());dialog.setVisible(false);
                    fileDone[0]=true;return false;
                }
            }
            for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()){
                 Dialog d=(Dialog)w;
                 if(active[0]==null){
                     if(children(d).stream().noneMatch(c->c instanceof JComboBox))continue;
                     active[0]=d;
                     configure(d,field(frame,member),key,id,change,growth);
                     return false;
                 }
                 if(fileDone[0]&&active[0]==d){
                    for(Component c:children(d))if(c instanceof JButton&&"OK".equals(((JButton)c).getText())){
                        log(key,"confirm",d.getTitle(),true,change,growth);
                        // The release mutates JChart from the worker thread. Hide
                        // the existing view until Tracer shows the complete plot.
                        if(added)temporal.setVisible(false);
                        ((JButton)c).doClick(0);return true;
                    }
                 }
            }
            return false;
        },7000);
        final TemporalAnalysisFrame[] produced={null};
        waitUntil("curve "+key,()->{
            if(added&&temporal.isShowing()&&layers(temporal).size()>n){produced[0]=temporal;return true;}
            for(Frame f:Frame.getFrames())if(f instanceof TemporalAnalysisFrame&&f.isShowing()&&!previous.contains(f)&&!layers((TemporalAnalysisFrame)f).isEmpty()){
                produced[0]=(TemporalAnalysisFrame)f;return true;
            }
            for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()){
                String title=((Dialog)w).getTitle();
                if(title!=null&&(title.toLowerCase(Locale.ROOT).contains("error")||title.toLowerCase(Locale.ROOT).contains("exception"))){
                    inspect(key+".error",w);throw new IOException(title);
                }
            }
            return false;
        },8000);
        export(key,produced[0]);
        if(!added)edt(()->{produced[0].dispose();return null;});
    }
    static void run(File input)throws Exception{
        Files.createDirectories(output);
        audit=Files.newBufferedWriter(output.resolve("analysis.tsv"),StandardCharsets.UTF_8,StandardOpenOption.CREATE_NEW);
        log("phase","kind","name","enabled","value","details");
        openFile(input);
        waitUntil("loading",()->!files().isEmpty()&&ready(files().get(0)),skygridOnly?90000:15000);
        LogFileTraces t=edt(()->files().get(0));
        if(skygridOnly){
            log("selection","parameters","count",true,t.getTraceCount(),"");
            log("selection","states","burnin",true,t.getBurnIn(),t.getBurninStateCount());
            log("selection","samples","retained",true,t.getStateCount(),t.getStepSize());
            log("selection","states","extent",true,t.getMaxState()-(t.getStateCount()-1L)*t.getStepSize(),t.getMaxState());
            selected(0);
            // A standalone SkyGrid window does not require an existing temporal analysis.
            analyse("skygrid",frame.getSkyGridAction(),"skyGridDialog",false,-1,-1,false);
            audit.close();
            return;
        }
        edt(()->{frame.setBurnIn(0,0);return null;});
        waitUntil("zero burn",()->ready(t)&&t.getBurnIn()==0,15000);
        selected(0);
        dialog("temporal",frame.getCreateTemporalAnalysisAction(),true);
        waitUntil("temporal",()->frame.getAddDemographicAction().isEnabled(),4000);
        for(int i=0;i<models.length;i++){
            analyse(models[i],frame.getAddDemographicAction(),"demographicDialog",true,i,-1,false);
        }
        TemporalAnalysisFrame view=(TemporalAnalysisFrame)field(frame,"temporalAnalysisFrame");
        choices(view,"temporal.center","Median");
        button(view,"temporal.interval","Solid interval",false);
        button(view,"temporal.axes","Axes...",true);
        Files.writeString(output.resolve("temporal.tsv"),edt(view::toString));
        action("temporal-pdf",view.getExportPDFAction(),output.resolve("temporal.pdf"));
        action("temporal-table",view.getExportDataTableAction(),output.resolve("temporal-data.tsv"));
        edt(()->{
            view.doCopy();
            String text=(String)Toolkit.getDefaultToolkit().getSystemClipboard().getData(java.awt.datatransfer.DataFlavor.stringFlavor);
            log("temporal","copy","table",true,text.equals(view.toString()),text.length());
            Files.writeString(output.resolve("temporal-clipboard.tsv"),text,StandardOpenOption.CREATE_NEW);
            return null;
        });
        for(int k=0;k<5;k++){
            analyse(new String[]{"skyline","skyline-linear","skyline-rate","skyline-exponential","skyline-exponential-rate"}[k],frame.getAddBayesianSkylineAction(),"bayesianSkylineDialog",true,-1,new int[]{0,1,1,2,2}[k],k==2||k==4);
        }
        analyse("time-density",frame.getAddTimeDensityAction(),"timeDensityDialog",true,-1,-1,false);
        analyse("skyride",frame.getGMRFSkyrideAction(),"gmrfSkyrideDialog",false,-1,-1,false);
        analyse("skygrid",frame.getSkyGridAction(),"skyGridDialog",false,-1,-1,false);
        analyse("lineages",frame.getLineagesThroughTimeAction(),"lineagesThroughTimeDialog",false,-1,-1,false);
        String[] cases={"lower","median","mean","upper","fixed","fixed-calendar","fixed-calendar-manual","fixed-manual","fixed-offset"};
        for(int i=0;i<cases.length;i++){
            analyse("root-"+cases[i],frame.getDemographicAction(),"demographicDialog",false,1,Math.min(i,4),false);
        }
        audit.close();
    }
    public static void main(String[] args){
        try{
            if(args.length!=3)throw new IllegalArgumentException("input.log input.trees outputFolder");
            skygridOnly=args[1].equals("--skygrid");
            start();trees=new File(args[1]).getAbsoluteFile();output=Paths.get(args[2]).toAbsolutePath();
            run(new File(args[0]).getAbsoluteFile());System.exit(0);
        }catch(Throwable e){e.printStackTrace();System.exit(1);}
    }
}
