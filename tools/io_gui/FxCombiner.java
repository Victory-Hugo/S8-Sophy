// Test-only JavaFX driver for the original LogCombiner main class. The
// Add/File chooser and Save dialog use real X keyboard events in Xvfb.
import java.awt.Robot;
import java.awt.Toolkit;
import java.awt.datatransfer.StringSelection;
import java.awt.event.KeyEvent;
import java.io.*;
import java.util.concurrent.*;
import javafx.application.Platform;
import javafx.scene.control.*;
import javafx.stage.Window;
import javafx.stage.Stage;
import javafx.scene.Scene;
import javafx.scene.layout.StackPane;
import javafx.scene.input.*;
import javafx.geometry.Point2D;
import java.awt.event.InputEvent;
import java.util.Collections;
import beastfx.app.tools.LogCombiner;
import beastfx.app.tools.FileInfo;

public class FxCombiner {
    private static final PrintStream trace=System.out;
    private static Robot robot;
    private static <T> T ui(Callable<T> c)throws Exception{
        FutureTask<T> task=new FutureTask<>(c);
        Platform.runLater(task);
        return task.get(9,TimeUnit.SECONDS);
    }
    private static <T> T await(Callable<T> c,String message)throws Exception{
        long start=System.nanoTime();
        while(System.nanoTime()-start<14_000_000_000L){
            try{
                T value=ui(c);if(value!=null)return value;
            }catch(IllegalStateException notYetStarted){}
            Thread.sleep(20);
        }
        throw new AssertionError(message);
    }
    static void verify(boolean b,String msg){if(!b)throw new AssertionError(msg);}
    private static void key(int k){
        robot.keyPress(k);robot.keyRelease(k);
    }
    private static void paste(File file)throws Exception{
        Toolkit.getDefaultToolkit().getSystemClipboard().setContents(new StringSelection(file.getAbsolutePath()),null);
        robot.keyPress(KeyEvent.VK_CONTROL);
        key(KeyEvent.VK_L);
        robot.keyRelease(KeyEvent.VK_CONTROL);
        robot.delay(100);
        robot.keyPress(KeyEvent.VK_CONTROL);
        key(KeyEvent.VK_A);key(KeyEvent.VK_V);
        robot.keyRelease(KeyEvent.VK_CONTROL);
        robot.delay(200);
        key(KeyEvent.VK_ENTER);
    }
    private static void choose(DialogPane pane,String button,File file)throws Exception{
        Platform.runLater(()->((Button)pane.lookup("#"+button)).fire());
        trace.println("chooser "+button+" file="+file.getName());
        robot.delay(650);
        paste(file);
        robot.delay(420);
    }
    private static void drop(TableView<FileInfo> table,File file)throws Exception{
        Stage[] source={null};
        Point2D[] points=ui(()->{
            Stage stage=new Stage();source[0]=stage;
            stage.initOwner(table.getScene().getWindow());
            Label label=new Label("Synthetic file");
            label.setPrefSize(130,60);
            label.setOnMousePressed(e->trace.println("begin drag"));
            table.addEventFilter(DragEvent.DRAG_ENTERED,e->trace.println("table drag enter"));
            table.addEventFilter(DragEvent.DRAG_DROPPED,e->trace.println("table drop hasFiles="+e.getDragboard().hasFiles()));
            label.setOnDragDetected(e->{
                Dragboard db=label.startDragAndDrop(TransferMode.COPY);
                ClipboardContent files=new ClipboardContent();
                files.putFiles(Collections.singletonList(file.getAbsoluteFile()));
                db.setContent(files);e.consume();
            });
            stage.setScene(new Scene(new StackPane(label),130,60));
            stage.setX(5);stage.setY(100);stage.show();
            stage.toFront();stage.requestFocus();
            return new Point2D[]{label.localToScreen(55,25),table.localToScreen(125,110)};
        });
        trace.println("drag path "+points[0]+" to "+points[1]);
        robot.delay(400);
        robot.mouseMove((int)points[0].getX(),(int)points[0].getY());
        robot.mousePress(InputEvent.BUTTON1_DOWN_MASK);
        for(int i=1;i<=32;i++){
            Point2D p=points[0].multiply(1.0-i/32.0).add(points[1].multiply(i/32.0));
            robot.mouseMove((int)p.getX(),(int)p.getY());
        }
        robot.delay(300);robot.mouseRelease(InputEvent.BUTTON1_DOWN_MASK);
        await(()->table.getItems().size()==1?true:null,"drag/drop not delivered");
        ui(()->{source[0].close();return true;});
        trace.println("drop accepted");
    }
    @SuppressWarnings("unchecked")
    private static void edit(TableView<FileInfo> table,int row,int value){
        TableColumn<FileInfo,Integer> col=(TableColumn<FileInfo,Integer>)table.getColumns().get(1);
        TablePosition<FileInfo,Integer> pos=new TablePosition<>(table,row,col);
        col.getOnEditCommit().handle(new TableColumn.CellEditEvent<>(table,pos,TableColumn.editCommitEvent(),value));
        verify(table.getItems().get(row).getBurnin()==value,"edit not committed");
    }
    @SuppressWarnings("unchecked")
    private static void drive(String[] args)throws Exception{
        String mode=args[1];File out=new File(args[0]);
        DialogPane pane=await(()->{
            for(Window w:Window.getWindows()){
                if(!w.isShowing()||w.getScene()==null)continue;
                if(w.getScene().getRoot() instanceof DialogPane p&&p.lookup("#filesTable")!=null)return p;
            }
            return null;
        },"no combiner dialog");
        robot=new Robot();robot.setAutoDelay(20);
        TableView<FileInfo> table=ui(()->{
            ComboBox<?> file=(ComboBox<?>)pane.lookup("#fileTypeCombo");
            ComboBox<?> resample=(ComboBox<?>)pane.lookup("#resampleCombo");
            verify(file.getSelectionModel().getSelectedIndex()==0,"file type");
            verify(resample.getSelectionModel().getSelectedIndex()==0,"resample");
            verify(pane.lookup("#resampleText").isDisabled(),"resample editor");
            verify(!((CheckBox)pane.lookup("#decimalCheck")).isSelected(),"decimal");
            verify(!((CheckBox)pane.lookup("#renumberOutput")).isSelected(),"renumber");
            verify(pane.lookup("#delButton").isDisabled()&&pane.lookup("#fillDownButton").isDisabled(),"remove and fill");
            trace.println("default file=log decimal=false renumber=false resample=false remove=false fill=false");
            if(mode.equals("tree"))file.getSelectionModel().select(1);
            return (TableView<FileInfo>)pane.lookup("#filesTable");
        });
        if(mode.equals("quit")){
            trace.println("action Cancel");
            ui(()->{((Button)pane.lookupButton(ButtonType.CANCEL)).fire();return true;});
            return;
        }
        choose(pane,"addButton",new File(args[2]));
        ui(()->{
            verify(table.getItems().size()==1,"first file");
            verify(table.getItems().get(0).getBurnin()==10,"initial burnin");
            table.getSelectionModel().clearAndSelect(0);
            verify(!pane.lookup("#delButton").isDisabled(),"remove should be available");
            ((Button)pane.lookup("#delButton")).fire();
            verify(table.getItems().isEmpty(),"remove file");
            trace.println("default row burnin=10 add/remove verified");
            return true;
        });
        if(mode.equals("drop"))drop(table,new File(args[2]));
        else for(int i=2;i<args.length;i++)choose(pane,"addButton",new File(args[i]));
        ui(()->{
            verify(table.getItems().size()==args.length-2,"input file count");
            if(table.getItems().size()>1){
                edit(table,0,20);
                table.getSelectionModel().clearSelection();table.getSelectionModel().selectAll();
                verify(!pane.lookup("#fillDownButton").isDisabled(),"fill should be available");
                ((Button)pane.lookup("#fillDownButton")).fire();
                for(FileInfo item:table.getItems())verify(item.getBurnin()==20,"fill down values");
                trace.println("Fill down burnin=20 verified");
            }
            for(int i=0;i<table.getItems().size();i++){
                FileInfo file=table.getItems().get(i);
                int burn=mode.equals("tree")?0:10+10*i;
                edit(table,i,burn);trace.println("chain "+(i+1)+" percent="+file.getBurnin());
            }
            if(mode.equals("frequency")||mode.equals("every")||mode.equals("tree")){
                int strategy=mode.equals("every")?2:1;
                ((ComboBox<?>)pane.lookup("#resampleCombo")).getSelectionModel().select(strategy);
                TextField editor=(TextField)pane.lookup("#resampleText");
                verify(!editor.isDisabled(),"frequency editor");
                editor.setText(strategy==1?"2000":"2");
                trace.println("strategy="+strategy+" interval="+editor.getText());
            }
            if(!mode.equals("every")){
                ((CheckBox)pane.lookup("#decimalCheck")).fire();
                ((CheckBox)pane.lookup("#renumberOutput")).fire();
                trace.println("selected decimal=true renumber=true");
            }
            if(!mode.equals("frequency"))((TextField)pane.lookup("#fileNameText")).setText(out.getAbsolutePath());
            return true;
        });
        if(mode.equals("frequency"))choose(pane,"browseButton",out);
        ui(()->{((Button)pane.lookupButton(ButtonType.OK)).fire();return true;});
        await(()->{
            for(Window w:Window.getWindows()) {
                if(w.getScene().getRoot() instanceof TextArea area&&area.getText().contains("Wrote ")&&out.isFile()&&out.length()>0)return true;
            }
            return null;
        },"output not closed");
        trace.println("action OK bytes="+out.length());System.exit(0);
    }
    public static void main(String[] args)throws Exception{
        Thread runner=new Thread(()->{
            try{drive(args);}
            catch(Throwable e){e.printStackTrace(trace);System.exit(2);}
        });
        runner.start();
        LogCombiner.main(new String[]{});
    }
}
