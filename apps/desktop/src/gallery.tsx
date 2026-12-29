import { type CSSProperties, type ReactNode, useId, useState } from "react";

import type { ImageView, JobView, WarningView } from "./generated";
import { JobAlerts, JobChoice, Unread } from "./job";
import { Picture, PicturesSwitch, Thumbnail } from "./media";
import { messages } from "./messages";
import { moveFocus } from "./records";
import type { Run } from "./run";
import { type Comparing, Similar } from "./similar";
import { Badge, Card, Empty, Facts, Icon, Workbench } from "./ui";
import { most, useChosenJob, useFirstVisit, useJob } from "./visit";

const text = messages.analysis;

export const hasImages = (job: JobView) => job.status !== "RUNNING" && job.images > 0;

const nameOf = (image: ImageView) => image.original ?? image.path;
const fileOf = (image: ImageView) => nameOf(image).split("/").at(-1) ?? nameOf(image);

/** Quando uma imagem foi tirada: a hora da câmara, como lá está, e a dos satélites. Sem fuso não se converte. */
export function ImageDates({ image }: { image: ImageView }) {
  return (
    <>
      {image.takenMs !== null && (
        <Facts
          facts={[
            [text.here, text.timeOf(image.takenMs)],
            [text.inUtc, text.utc(image.takenMs)],
          ]}
        />
      )}
      <p className="free">{text.takenRaw(image)}</p>
      {text.takenKind(image) !== null && <p>{text.takenKind(image)}</p>}
      {image.gpsMs !== null && (
        <p>
          {text.gpsTime(image.gpsMs)}
          <br />
          <small>{text.utc(image.gpsMs)}</small>
        </p>
      )}
    </>
  );
}

/** O que uma imagem diz de si própria. */
function Detail(props: { caseId: string; image: ImageView | null; comparing: Comparing; run: Run }) {
  const { image } = props;
  if (image === null)
    return (
      <Empty icon="image">
        <p>{text.chooseImage}</p>
      </Empty>
    );
  const camera: [string, ReactNode][] = [[text.camera, text.cameraOf(image)]];
  const file: [string, ReactNode][] = [[text.file, image.original ?? image.path]];
  if (image.original !== null) file.push([text.storedAs, image.path]);
  return (
    <div className="inspector" key={image.number}>
      <h5 className="free">
        <Icon name="image" />
        {fileOf(image)}
      </h5>
      <p>
        <small>{text.imageNumber(image.number, image.format)}</small>
      </p>
      <p role={image.state === "READ" ? undefined : "alert"}>{text.imageState(image)}</p>
      <Picture objectId={image.objectId} name={nameOf(image)} />
      <Card title={text.dates}>
        <ImageDates image={image} />
      </Card>
      <Card title={text.imagePlace}>
        <p>{image.place === null ? text.noPlace : text.placeOf(image.place)}</p>
        {image.altitude !== null && <p>{text.altitude(image.altitude)}</p>}
      </Card>
      <Card title={text.camera} icon="image">
        <Facts facts={camera} />
        {image.software !== null && <p className="free">{text.software(image.software)}</p>}
      </Card>
      <Card title={text.file} icon="file">
        <Facts facts={file} />
      </Card>
      <Similar
        key={props.comparing.among}
        caseId={props.caseId}
        objectId={image.objectId}
        comparing={props.comparing}
        run={props.run}
      />
    </div>
  );
}

/** As imagens de uma análise. Primeiro vêm as que têm local. */
function JobImages(props: {
  caseId: string;
  job: JobView;
  comparing: Comparing;
  run: Run;
  size: number;
}) {
  const { caseId, job, run } = props;
  const jobId = job.id;
  const { view, error: unread, retry } = useJob("images", caseId, job, run);
  const [images, setImages] = useState<ImageView[]>([]);
  const [chosen, setChosen] = useState<ImageView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const counts = view?.images ?? null;
  const left = (counts?.total ?? job.images) - images.length;
  const serious = view?.warnings.filter(({ gap }: WarningView) => gap) ?? [];

  const more = async () => {
    if (busy) return;
    setBusy(true);
    setError(
      await run("list_images", { caseId, jobId, skip: images.length }, (page) => {
        setImages([...images, ...page]);
        if (images.length === 0) setChosen(page[0] ?? null);
      }),
    );
    setBusy(false);
  };
  useFirstVisit("images", () => void more());

  const entry = chosen?.number ?? images[0]?.number;
  const style = { "--tile": `${String(props.size)}px` } as CSSProperties;
  return (
    <>
      {unread !== null && <Unread error={unread} onRetry={retry} />}
      {error !== null && <p role="alert">{error}</p>}
      <JobAlerts job={job} />
      {serious.length > 0 && (
        <ul role="alert">
          {serious.map((warning) => (
            <li key={warning.code}>{text.warning(warning)}</li>
          ))}
        </ul>
      )}
      <Workbench right={{ label: text.imageDetail, children: <Detail caseId={caseId} image={chosen} comparing={props.comparing} run={run} /> }}>
        <div className="pad">
          {unread === null && <p>{counts ? text.imageCounts(counts) : messages.working}</p>}
          <details>
            <summary>{text.aboutImages}</summary>
            <p>{text.imagesHint}</p>
          </details>
          <ul
            className="tiles"
            style={style}
            aria-label={text.images}
            onKeyDown={(event) => {
              const [first, ...rest] = event.currentTarget.children;
              const top = first?.getBoundingClientRect().top;
              // Quantas cabem numa fila depende da largura do painel.
              const next = rest.findIndex((one) => one.getBoundingClientRect().top !== top);
              moveFocus(event, "button", next < 0 ? images.length : next + 1);
            }}
          >
            {images.map((image) => {
              const choose = () => {
                setChosen(image);
              };
              return (
                <li key={image.number}>
                  <button
                    type="button"
                    className="plain tile"
                    aria-pressed={image.number === chosen?.number}
                    tabIndex={image.number === entry ? 0 : -1}
                    onClick={choose}
                    onFocus={choose}
                  >
                    <Thumbnail objectId={image.objectId} />
                    <span className="line">{fileOf(image)}</span>
                    <small>{text.tileDate(image)}</small>
                    {image.place !== null && <Badge tone="info">{text.hasPlace}</Badge>}
                    {image.state !== "READ" && <Badge tone="warn">{text.imageProblem}</Badge>}
                  </button>
                </li>
              );
            })}
          </ul>
          {left > 0 && (
            <button type="button" aria-disabled={busy} onClick={() => void more()}>
              {images.length === 0 ? text.showImages : text.more(left)}
            </button>
          )}
        </div>
      </Workbench>
    </>
  );
}

/** O ecrã das imagens. Só se veem depois de alguém o pedir. */
export function Gallery(props: {
  caseId: string;
  jobs: JobView[];
  jobId: string | null;
  onJob: (jobId: string) => void;
  comparing: Comparing;
  run: Run;
}) {
  const [size, setSize] = useState(144);
  const id = useId();
  const jobs = props.jobs.filter(hasImages);
  const best = most(jobs, ({ images }) => images);
  const job = useChosenJob("images", jobs, props.jobId, props.onJob, best);
  if (job === undefined)
    return (
      <Empty icon="image">
        <p>{text.noImages}</p>
      </Empty>
    );
  return (
    <>
      <div className="toolbar">
        <JobChoice jobs={jobs} job={job} onJob={props.onJob} />
        <div className="pick">
          <label htmlFor={id}>{text.tileSize}</label>
          <input
            id={id}
            type="range"
            min={96}
            max={288}
            step={24}
            value={size}
            onChange={(event) => {
              setSize(event.currentTarget.valueAsNumber);
            }}
          />
        </div>
        <PicturesSwitch />
      </div>
      <JobImages
        key={job.id}
        caseId={props.caseId}
        job={job}
        comparing={props.comparing}
        run={props.run}
        size={size}
      />
    </>
  );
}
